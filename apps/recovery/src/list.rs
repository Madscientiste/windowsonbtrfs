//! Finds the snapshots on the disk, and what the boot loader left.

use std::{fs, path::Path, ptr::null_mut};

use anyhow::{Context, Result};
use windows_sys::Win32::{
    Foundation::{ERROR_ENVVAR_NOT_FOUND, GetLastError},
    System::{
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyW},
        WindowsProgramming::GetFirmwareEnvironmentVariableW,
    },
};
use wob_disk::windows::wide;

use crate::{
    remove::MARK,
    rules::{self, Found, Snapshot, TOP},
    windows::{DRIVE, KEPT, Place, show, snapshot_id},
};

pub struct Disk {
    pub snapshots: Vec<Snapshot>,
    pub runs_normal: bool,
}

impl Disk {
    pub fn read() -> Result<Self> {
        let place = Place::find()?;
        let mut found = vec![];
        collect(&place.folder, false, &mut found)?;
        if place.running != TOP {
            // The first version of this program took snapshots inside the Windows that ran.
            collect(&Path::new(DRIVE).join("Snapshots"), false, &mut found)?;
        }
        found.push(Found {
            id: TOP,
            name: String::new(),
            path: place.top.clone(),
            read_only: false,
            in_daily: false,
            half_deleted: false,
        });
        let mut snapshots: Vec<_> = rules::once(found)
            .into_iter()
            .map(|f| Snapshot::new(f, place.running))
            .collect();
        let runs_normal = runs_normal();
        rules::lock(&mut snapshots, runs_normal);
        rules::sort(&mut snapshots);
        Ok(Self {
            snapshots,
            runs_normal,
        })
    }
}

fn collect(folder: &Path, in_daily: bool, found: &mut Vec<Found>) -> Result<()> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other.with_context(|| format!("read {}", show(folder)))?,
    };
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let (path, name) = (
            entry.path(),
            entry.file_name().to_string_lossy().into_owned(),
        );
        let Some(id) = snapshot_id(&path)? else {
            if name == "Daily" && !in_daily {
                collect(&path, true, found)?;
            }
            continue;
        };
        let half_deleted = path.join(MARK).exists();
        // The boot menu looks for this file too. Without it, this is no Windows, and none of our business.
        if !half_deleted && !path.join(r"Windows\System32\ntoskrnl.exe").exists() {
            continue;
        }
        let read_only = entry.metadata()?.permissions().readonly();
        if !read_only {
            collect(&path.join("Snapshots"), false, found)?;
        }
        found.push(Found {
            id,
            name,
            path,
            read_only,
            in_daily,
            half_deleted,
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
