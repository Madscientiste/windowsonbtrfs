//! The Windows calls: the requests to the btrfs driver.

use std::{
    fs::{self, File, OpenOptions},
    mem::size_of,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::{
    Storage::FileSystem::{
        FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_TRAVERSE, GetDiskFreeSpaceExW,
    },
    System::{
        Registry::{
            HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, REG_OPTION_VOLATILE, RegCloseKey, RegCreateKeyExW,
        },
        SystemInformation::GetLocalTime,
    },
};
use wob_disk::windows::{enable_privilege, fs_control, wide};

use crate::rules::{Stamp, TOP};

pub const DRIVE: &str = r"\\?\C:\";
const FIRST_FILE: u64 = 0x100;
const STATUS_OBJECT_NAME_COLLISION: i32 = 0xC000_0035_u32 as i32;

const GET_FILE_IDS: u32 = 0x0022_20a6;
const CREATE_SNAPSHOT: u32 = 0x0022_20ad;
const SET_DEFAULT_SUBVOL: u32 = 0x0022_2280;

/// This key is gone after a restart. Until then, the loader's note no longer says what starts by default.
pub const KEPT: &str = r"SOFTWARE\WindowsOnBtrfs\KeptSinceStart";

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

/// The snapshot that a folder is the top of, or nothing for a normal folder. The empty folder that stands for a
/// snapshot inside another snapshot is a normal one here.
pub fn snapshot_id(path: &Path) -> Result<Option<u64>> {
    #[repr(C)]
    #[derive(Default)]
    struct Ids {
        snapshot: u64,
        file: u64,
        top: i32,
    }
    let mut ids = Ids::default();
    let output = unsafe { std::slice::from_raw_parts_mut((&raw mut ids).cast(), size_of::<Ids>()) };
    let (status, _) = fs_control(
        &open_dir(path, FILE_READ_ATTRIBUTES)?,
        GET_FILE_IDS,
        &[],
        output,
    );
    ensure!(
        status >= 0,
        "C: is not on btrfs, or its driver is too old (status {status:#010x})"
    );
    Ok((ids.file == FIRST_FILE).then_some(ids.snapshot))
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
        let running = snapshot_id(drive)?.context("C: is not the top of a Windows")?;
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

    /// Takes a snapshot of the Windows that runs now. Returns its folder.
    pub fn take(&self, name: &str, daily: bool) -> Result<PathBuf> {
        let folder = if daily {
            self.folder.join("Daily")
        } else {
            self.folder.clone()
        };
        fs::create_dir_all(&folder).with_context(|| format!("make {}", show(&folder)))?;
        let windows = open_dir(Path::new(DRIVE), FILE_TRAVERSE)?;
        let name_utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        // btrfs_create_snapshot in btrfsioctl.h: the handle, read-only, posix, then the name with its length.
        let mut input = (windows.as_raw_handle() as u64).to_le_bytes().to_vec();
        input.extend(1u32.to_le_bytes());
        input.extend(0u32.to_le_bytes());
        input.extend((name_utf16.len() as u16).to_le_bytes());
        input.extend(name_utf16);
        let folder_open = open_dir(&folder, FILE_ADD_SUBDIRECTORY)?;
        match fs_control(&folder_open, CREATE_SNAPSHOT, &input, &mut []).0 {
            STATUS_OBJECT_NAME_COLLISION => bail!("a snapshot named \"{name}\" exists already"),
            status if status < 0 => bail!("the driver took no snapshot (status {status:#010x})"),
            _ => Ok(folder.join(name)),
        }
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
    let mut key = null_mut();
    unsafe {
        let path = wide(KEPT);
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            path.as_ptr(),
            0,
            null(),
            REG_OPTION_VOLATILE,
            KEY_ALL_ACCESS,
            null(),
            &mut key,
            null_mut(),
        );
        RegCloseKey(key);
    }
    Ok(())
}

pub fn free_space() -> Result<u64> {
    let mut free = 0;
    let ok =
        unsafe { GetDiskFreeSpaceExW(wide(DRIVE).as_ptr(), null_mut(), null_mut(), &mut free) };
    ensure!(ok != 0, "Windows did not say how much space is free");
    Ok(free)
}

/// Makes the driver write all it holds.
pub fn save() -> Result<()> {
    let volume = OpenOptions::new().read(true).write(true).open(r"\\.\C:")?;
    volume.sync_all().context("save C:")
}
