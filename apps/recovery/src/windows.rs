//! The Windows calls: the requests to the btrfs driver.

use std::{
    fs::{File, OpenOptions},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::{
    Storage::FileSystem::{
        FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_TRAVERSE, GetDiskFreeSpaceExW,
    },
    System::{
        LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories},
        Registry::{
            HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, KEY_READ, REG_OPTION_NON_VOLATILE,
            REG_OPTION_VOLATILE, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegGetValueW,
            RegOpenKeyExW, RegQueryValueExW,
        },
        SystemInformation::GetLocalTime,
    },
};
use wob_disk::windows::{enable_privilege, fs_control, wide};

use crate::{
    node::Node,
    rules::{Stamp, TOP},
};

pub const DRIVE: &str = r"\\?\C:\";
const STATUS_OBJECT_NAME_COLLISION: i32 = 0xC000_0035_u32 as i32;

const CREATE_SNAPSHOT: u32 = 0x0022_20ad;
const SET_DEFAULT_SUBVOL: u32 = 0x0022_2280;

pub const SETTINGS: &str = r"SOFTWARE\WindowsOnBtrfs";

/// This key is gone after a restart. Until then, the loader's note no longer says what starts by default.
pub const KEPT: &str = r"SOFTWARE\WindowsOnBtrfs\KeptSinceStart";

pub fn libraries_from_system32() -> bool {
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) != 0 }
}

pub fn now() -> Stamp {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    Stamp {
        year: t.wYear,
        month: t.wMonth,
        day: t.wDay,
        hour: t.wHour,
        minute: t.wMinute,
    }
}

fn open_dir(path: &Path, access: u32) -> Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .with_context(|| format!("open {}", show(path)))
}

/// A path without the prefix for long names.
pub fn show(path: &Path) -> String {
    path.display()
        .to_string()
        .trim_start_matches(r"\\?\")
        .to_owned()
}

/// The place of the snapshots on this disk.
pub struct Place {
    /// The Windows that runs now.
    pub running: u64,
    pub top: PathBuf,
    /// It is the same folder for every Windows on this disk.
    pub folder: PathBuf,
}

impl Place {
    pub fn find() -> Result<Self> {
        for name in [
            "SeBackupPrivilege",
            "SeRestorePrivilege",
            "SeSystemEnvironmentPrivilege",
            "SeManageVolumePrivilege",
        ] {
            enable_privilege(name, "get the rights for snapshots (run as administrator)")?;
        }
        let drive = Path::new(DRIVE);
        let running = Node::open(drive, 0)
            .context("C: is not on btrfs, or its driver is too old")?
            .snapshot()
            .context("C: is not the top of a Windows")?;
        // The driver shows the top of the disk here when another Windows than the first one runs.
        let top = if running == TOP {
            drive.to_owned()
        } else {
            drive.join("$Root")
        };
        let folder = top.join("Snapshots");
        Ok(Self {
            running,
            top,
            folder,
        })
    }

    /// Opens the folder for new snapshots. Makes it first when it isn't there, and repairs who can change it.
    pub fn open_folder(&self, daily: bool) -> Result<(PathBuf, Node)> {
        let mut path = self.folder.clone();
        let mut folder = Node::open(&self.top, 0)
            .and_then(|top| top.our_folder("Snapshots", FILE_ADD_SUBDIRECTORY))
            .with_context(|| format!("make {}", show(&path)))?;
        if daily {
            path.push("Daily");
            folder = folder
                .our_folder("Daily", FILE_ADD_SUBDIRECTORY)
                .with_context(|| format!("make {}", show(&path)))?;
        }
        Ok((path, folder))
    }

    /// Takes a snapshot of the Windows that runs now. Returns its folder.
    pub fn take(&self, name: &str, daily: bool) -> Result<PathBuf> {
        let (path, folder) = self.open_folder(daily)?;
        let windows = open_dir(Path::new(DRIVE), FILE_TRAVERSE)?;
        let name_utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        // btrfs_create_snapshot in btrfsioctl.h: the handle, read-only, posix, then the name with its length.
        let mut input = (windows.as_raw_handle() as u64).to_le_bytes().to_vec();
        input.extend(1u32.to_le_bytes());
        input.extend(0u32.to_le_bytes());
        input.extend((name_utf16.len() as u16).to_le_bytes());
        input.extend(name_utf16);
        match fs_control(folder.file(), CREATE_SNAPSHOT, &input, &mut []).0 {
            STATUS_OBJECT_NAME_COLLISION => bail!("a snapshot named \"{name}\" exists already"),
            status if status < 0 => bail!("the driver took no snapshot (status {status:#010x})"),
            _ => Ok(path.join(name)),
        }
    }
}

fn make_key(path: &str, kind: u32) {
    let mut key = null_mut();
    unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            wide(path).as_ptr(),
            0,
            null(),
            kind,
            KEY_ALL_ACCESS,
            null(),
            &mut key,
            null_mut(),
        );
        RegCloseKey(key);
    }
}

/// Makes the Windows that runs now the one that starts by default.
pub fn keep() -> Result<()> {
    let (status, _) = fs_control(
        &open_dir(Path::new(DRIVE), FILE_TRAVERSE)?,
        SET_DEFAULT_SUBVOL,
        &[],
        &mut [],
    );
    ensure!(
        status >= 0,
        "the driver did not keep this Windows (status {status:#010x})"
    );
    // The settings are in this key too. A key in one that goes away can't stay, so make it a lasting one first.
    make_key(SETTINGS, REG_OPTION_NON_VOLATILE);
    make_key(KEPT, REG_OPTION_VOLATILE);
    Ok(())
}

/// A text in the registry, below HKEY_LOCAL_MACHINE.
pub fn registry_text(key: &str, name: &str) -> Option<String> {
    let mut text = [0u16; 512];
    let mut size = size_of_val(&text) as u32;
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let text = String::from_utf16_lossy(&text[..size.min(1024) as usize / 2]);
    (error == 0).then(|| text.trim_end_matches('\0').to_owned())
}

/// Whether a key is there, or a value in it. Below HKEY_LOCAL_MACHINE.
pub fn registry_has(key: &str, value: Option<&str>) -> bool {
    let mut open = null_mut();
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            wide(key).as_ptr(),
            0,
            KEY_READ,
            &mut open,
        )
    } != 0
    {
        return false;
    }
    let there = value.is_none_or(|value| unsafe {
        RegQueryValueExW(
            open,
            wide(value).as_ptr(),
            null(),
            null_mut(),
            null_mut(),
            null_mut(),
        ) == 0
    });
    unsafe { RegCloseKey(open) };
    there
}

/// What is free on C:, and how big it is.
pub fn space() -> Result<(u64, u64)> {
    let (mut free, mut size) = (0, 0);
    let ok = unsafe { GetDiskFreeSpaceExW(wide(DRIVE).as_ptr(), null_mut(), &mut size, &mut free) };
    ensure!(ok != 0, "Windows did not say how much space is free");
    Ok((free, size))
}

/// Makes the driver write all it holds.
pub fn save() -> Result<()> {
    let volume = OpenOptions::new().read(true).write(true).open(r"\\.\C:")?;
    volume.sync_all().context("save C:")
}
