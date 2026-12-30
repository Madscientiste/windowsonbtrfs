//! What this computer needs. The checks that differ between systems are in one file per system.

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod system;

use std::{path::Path, process::Command};

use sysinfo::{Disks, System};

use crate::{event::Check, project::Project};

const GB: u64 = 1 << 30;
/// One Windows ISO, an NTFS VM, a btrfs VM and room for a test.
const DISK_GB: u64 = 60;
const VM_MEMORY_GB: u64 = 6;

pub fn checks(project: &Project) -> impl Iterator<Item = Check> {
    let lab = project.lab.clone();
    let shared: [Box<dyn FnOnce() -> Check>; 3] = [
        Box::new(docker),
        Box::new(memory),
        Box::new(move || disk(&lab)),
    ];
    system::checks()
        .into_iter()
        .chain(shared.into_iter().map(|check| check()))
}

fn docker() -> Check {
    match Command::new("docker")
        .args(["info", "--format", "{{.ServerVersion}}"])
        .output()
    {
        Ok(output) if output.status.success() => {
            Check::ok("Docker", String::from_utf8_lossy(&output.stdout).trim())
        }
        Ok(_) => Check::failed(
            "Docker",
            "installed, but it does not answer",
            system::START_DOCKER,
        ),
        Err(_) => Check::failed(
            "Docker",
            "not installed",
            "https://docs.docker.com/get-docker/",
        ),
    }
}

fn memory() -> Check {
    let Ok(mut system) = System::new() else {
        return Check::warning(
            "Memory",
            "could not read it",
            format!("have {VM_MEMORY_GB} GB free"),
        );
    };
    system.refresh_memory();
    let free = system.available_memory() / GB;
    let detail = format!("{free} GB free");
    if free >= VM_MEMORY_GB {
        Check::ok("Memory", detail)
    } else {
        Check::warning(
            "Memory",
            detail,
            format!("a VM uses {VM_MEMORY_GB} GB: close some programs first"),
        )
    }
}

/// The free space on the disk of the lab.
pub fn free_gb(lab: &Path) -> Option<u64> {
    let disks = Disks::new_with_refreshed_list().ok();
    // The lab folder may not exist yet, and the longest matching path is its own disk.
    let disk = disks
        .iter()
        .flat_map(|disks| disks.iter())
        .filter(|disk| lab.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len())?;
    Some(disk.available_space() / GB)
}

fn disk(lab: &Path) -> Check {
    let Some(free) = free_gb(lab) else {
        return Check::warning(
            "Disk",
            "could not read the free space",
            format!("have {DISK_GB} GB free"),
        );
    };
    let detail = format!("{free} GB free");
    // A lab that is already filled needs much less.
    if free >= DISK_GB || lab.join("vms").is_dir() {
        Check::ok("Disk", detail)
    } else {
        Check::failed(
            "Disk",
            detail,
            format!("free {DISK_GB} GB, or set LAB to a folder on another disk"),
        )
    }
}
