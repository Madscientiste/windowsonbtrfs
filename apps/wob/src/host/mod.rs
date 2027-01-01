//! What this computer needs. The checks that differ between systems are in one file per system.

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod system;

use std::{path::Path, process::Command};

use sysinfo::{Disks, System};

use crate::{
    event::{Check, Status},
    project::Project,
};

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

/// What is wrong with this computer. In the tests of wob, WOB_MISSING says it, such as "Docker,Virtualization".
pub fn problems(project: &Project) -> Vec<Check> {
    let Ok(missing) = std::env::var("WOB_MISSING") else {
        let failed = |check: &Check| check.status == Status::Failed;
        return checks(project).filter(failed).collect();
    };
    ["Docker", "Lab tools", "Virtualization"]
        .into_iter()
        .filter(|name| missing.contains(name))
        .map(|name| Check::failed(name, "it is missing", "install it"))
        .collect()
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

/// The free space on the disk of this folder.
pub fn free_gb(folder: &Path) -> Option<u64> {
    let disks = Disks::new_with_refreshed_list().ok()?;
    let mounts: Vec<_> = disks.iter().map(|disk| disk.mount_point()).collect();
    let disk = &disks.iter().as_slice()[disk_of(folder, &mounts)?];
    Some(disk.available_space() / GB)
}

/// Which of `mounts` holds this folder. A link counts for the disk it points to.
fn disk_of(folder: &Path, mounts: &[&Path]) -> Option<usize> {
    // The folder may not exist yet. On Windows, the full path has a form that no mount point has.
    let real = folder.canonicalize().ok().filter(|_| cfg!(unix));
    let folder = real.as_deref().unwrap_or(folder);
    let holds = |mount: &usize| folder.starts_with(mounts[*mount]);
    // The longest path that matches is its own disk.
    (0..mounts.len())
        .filter(holds)
        .max_by_key(|mount| mounts[*mount].as_os_str().len())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_on_the_disk_it_points_to() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let (first, second) = (dir.join("first"), dir.join("second"));
        for folder in [&first, &second] {
            std::fs::create_dir(folder).unwrap();
        }
        std::os::unix::fs::symlink(&second, first.join("vms")).unwrap();
        let mounts = [dir.as_path(), &first, &second];
        assert_eq!(disk_of(&first.join("vms"), &mounts), Some(2));
        assert_eq!(disk_of(&first.join("not-there-yet"), &mounts), Some(1));
    }
}
