//! Finds the snapshots on the disk, and what the boot loader left.

use std::{io::ErrorKind, path::Path, ptr::null_mut};

use anyhow::{Context, Result};
use windows_sys::Win32::{
    Foundation::{ERROR_ENVVAR_NOT_FOUND, GetLastError},
    Storage::FileSystem::FILE_LIST_DIRECTORY,
    System::{
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyW},
        WindowsProgramming::GetFirmwareEnvironmentVariableW,
    },
};
use wob_disk::windows::wide;

use crate::{
    node::Node,
    rules::{self, Found, Snapshot, TOP},
    windows::{DRIVE, KEPT, Place},
};

pub struct Disk {
    pub snapshots: Vec<Snapshot>,
    pub runs_normal: bool,
}

impl Disk {
    pub fn read() -> Result<Self> {
        let place = Place::find()?;
        let mut found = vec![];
        let top = Node::open(&place.top, 0).context("open the top of the disk")?;
        collect(&top, "Snapshots", false, &mut found)?;
        if place.running != TOP {
            // The first version of this program took snapshots inside the Windows that ran.
            let running = Node::open(Path::new(DRIVE), 0).context("open C:")?;
            collect(&running, "Snapshots", false, &mut found)?;
        }
        found.push(Found {
            id: TOP,
            name: String::new(),
            read_only: false,
            in_daily: false,
        });
        let mut snapshots: Vec<_> = rules::once(found)
            .into_iter()
            .map(|f| Snapshot::new(f, place.running))
            .collect();
        let runs_normal = runs_normal();
        rules::sort(&mut snapshots);
        Ok(Self {
            snapshots,
            runs_normal,
        })
    }
}

/// Finds the snapshots in one of the folders of this Windows or snapshot.
fn collect(parent: &Node, name: &str, in_daily: bool, found: &mut Vec<Found>) -> Result<()> {
    let name: Vec<u16> = name.encode_utf16().collect();
    let folder = match parent.child(&name, FILE_LIST_DIRECTORY) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        other => other.context("open the folder with the snapshots")?,
    };
    if !folder.is_folder() {
        return Ok(());
    }
    for name in folder
        .names()
        .context("read the folder with the snapshots")?
    {
        let node = match folder.child(&name, 0) {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            other => other.context("open a snapshot")?,
        };
        let name = String::from_utf16_lossy(&name);
        let Some(id) = node.snapshot() else {
            if name == "Daily" && !in_daily {
                collect(&folder, &name, true, found)?;
            }
            continue;
        };
        // The boot menu looks for this file too. Without it, this is no Windows, and none of our business.
        if node
            .find(&["Windows", "System32", "ntoskrnl.exe"], 0)?
            .is_none()
        {
            continue;
        }
        let read_only = node.is_read_only();
        if !read_only {
            collect(&node, "Snapshots", false, found)?;
        }
        found.push(Found {
            id,
            name,
            read_only,
            in_daily,
        });
    }
    Ok(())
}

/// Whether the Windows that runs now is the one that starts by default. When in doubt, it isn't.
fn runs_normal() -> bool {
    let mut key = null_mut();
    if unsafe { RegOpenKeyW(HKEY_LOCAL_MACHINE, wide(KEPT).as_ptr(), &mut key) } == 0 {
        unsafe { RegCloseKey(key) };
        return true;
    }
    // Our loader starts Microsoft's one and leaves this note: the id of the disk, then the snapshot or 0.
    let mut note = [0u8; 24];
    let size = unsafe {
        GetFirmwareEnvironmentVariableW(
            wide("WindowsOnBtrfsVolume").as_ptr(),
            wide("{6d0a7f15-2b43-4c9e-8f61-0e57b294d83c}").as_ptr(),
            note.as_mut_ptr().cast(),
            note.len() as u32,
        )
    };
    match size {
        24 => note[16..] == [0; 8],
        // A backup start leaves no note. Then the start options name the snapshot.
        0 if unsafe { GetLastError() } == ERROR_ENVVAR_NOT_FOUND => {
            start_options().is_some_and(|options| !options.to_uppercase().contains("SUBVOL="))
        }
        _ => false,
    }
}

fn start_options() -> Option<String> {
    let mut text = [0u16; 512];
    let mut size = size_of_val(&text) as u32;
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(r"SYSTEM\CurrentControlSet\Control").as_ptr(),
            wide("SystemStartOptions").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (error == 0).then(|| String::from_utf16_lossy(&text[..size as usize / 2]))
}
