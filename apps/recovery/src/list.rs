//! Finds the snapshots on the disk, and what the boot loader left.

use std::{ffi::OsString, io::ErrorKind, os::windows::ffi::OsStringExt, path::Path, ptr::null_mut};

use anyhow::{Context, Result};
use windows_sys::Win32::{
    Foundation::{ERROR_ENVVAR_NOT_FOUND, GetLastError},
    Storage::FileSystem::{FILE_LIST_DIRECTORY, READ_CONTROL},
    System::{
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyW},
        WindowsProgramming::GetFirmwareEnvironmentVariableW,
    },
};
use wob_disk::windows::wide;

use crate::{
    node::{Entry, Node},
    remove::{KERNEL, MARK},
    rights::is_trusted,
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
        let running = Node::open(Path::new(DRIVE), READ_CONTROL).context("open C:")?;
        let mut search = Search {
            owner: running.owner().context("read the owner of C:")?,
            found: vec![],
        };
        let top = Node::open(&place.top, 0).context("open the top of the disk")?;
        search.folder(&top, &place.top, "Snapshots", false)?;
        if place.running != TOP {
            // The first version of this program took snapshots inside the Windows that ran.
            search.folder(&running, Path::new(DRIVE), "Snapshots", false)?;
        }
        let mut found = search.found;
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

struct Search {
    /// A snapshot of Windows keeps the owner of C:\.
    owner: String,
    found: Vec<Found>,
}

impl Search {
    /// Finds the snapshots in one of the folders of this Windows or snapshot.
    fn folder(&mut self, parent: &Node, at: &Path, name: &str, in_daily: bool) -> Result<()> {
        let name_utf16: Vec<u16> = name.encode_utf16().collect();
        let folder = match parent.child(&name_utf16, FILE_LIST_DIRECTORY) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            other => other.context("open the folder with the snapshots")?,
        };
        if !folder.is_folder() {
            return Ok(());
        }
        let at = at.join(name);
        for Entry { name, .. } in folder
            .entries()
            .context("read the folder with the snapshots")?
        {
            let node = match folder.child(&name, READ_CONTROL) {
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                other => other.context("open a snapshot")?,
            };
            let path = at.join(OsString::from_wide(&name));
            let name = String::from_utf16_lossy(&name);
            let Some(id) = node.snapshot() else {
                if name == "Daily" && !in_daily {
                    self.folder(&folder, &at, &name, true)?;
                }
                continue;
            };
            let owner = node.owner().context("read the owner of a snapshot")?;
            // A normal user can make a subvolume that looks like one of ours, but can't give it away.
            let ours = owner == self.owner || is_trusted(&owner);
            // The boot menu looks for this file too. Without it, this is no Windows, and none of our business.
            let half_deleted = node.find(KERNEL, 0)?.is_none();
            if half_deleted && (!ours || node.find(&[MARK], 0)?.is_none()) {
                continue;
            }
            let read_only = node.is_read_only();
            if !read_only {
                self.folder(&node, &path, "Snapshots", false)?;
            }
            self.found.push(Found {
                id,
                name,
                path,
                read_only,
                in_daily: in_daily && ours,
                half_deleted,
            });
        }
        Ok(())
    }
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
