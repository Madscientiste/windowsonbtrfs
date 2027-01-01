//! One btrfs drive that Windows and Linux both write. Our driver opens every drive but C: read-only, unless its key in the
//! registry says otherwise. Linux has to protect the drive first: docs/features/shared-drive.md.

use std::{
    fs::{self, File, OpenOptions},
    io,
    mem::offset_of,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    ptr::null_mut,
    thread::sleep,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::{
    Storage::FileSystem::{
        BusType1394, BusTypeSd, BusTypeUsb, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
        GetVolumeInformationByHandleW,
    },
    System::{
        Ioctl::{
            FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_STORAGE_QUERY_PROPERTY,
            PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
            StorageDeviceProperty,
        },
        Registry::{HKEY_LOCAL_MACHINE, REG_DWORD, RegSetKeyValueW},
        SystemServices::FILE_READ_ONLY_VOLUME,
    },
};
use wob_disk::windows::{enable_privilege, fs_control, open_disk, request, wide};

use crate::{event::Drive, trust::number};

/// tools/shared-drive-setup.sh leaves it at the top of the drive, with the UUID in it, once Linux protects the drive.
const MARK: &str = ".shared-with-windows";
const READ_ONLY: &str = "Readonly";
// From btrfsioctl.h of the driver.
const GET_DEVICES: u32 = 0x0022_20BA;
const GET_UUID: u32 = 0x0022_20E2;

struct Volume {
    letter: char,
    root: File,
    uuid: String,
}

/// Each btrfs drive with a letter, but not the Windows that runs.
fn volumes() -> impl Iterator<Item = Volume> {
    ('D'..='Z').filter_map(|letter| {
        let root = open_root(letter).ok()?;
        let mut id = [0; 16];
        if fs_control(&root, GET_UUID, &[], &mut id).0 != 0 {
            return None;
        }
        let hex = format!("{:032x}", u128::from_be_bytes(id));
        let uuid = [
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..],
        ]
        .join("-");
        Some(Volume { letter, root, uuid })
    })
}

impl Volume {
    /// On one partition of a disk that stays in the PC. The Linux half takes no other one.
    fn can_be_shared(&self) -> bool {
        let mut devices = [0; 4096];
        if fs_control(&self.root, GET_DEVICES, &[], &mut devices).0 != 0 {
            return false;
        }
        // btrfs_device: the place of the next one, which the last one doesn't have, and the number of the disk.
        let field =
            |at: usize| u32::from_le_bytes(devices[at..at + 4].try_into().expect("4 bytes"));
        field(0) == 0 && open_disk(field(40), false).is_ok_and(|disk| is_internal(&disk))
    }

    /// Its name, and whether Windows may write to it now. That only follows the registry once the drive opens again.
    fn label_and_mode(&self) -> (String, bool) {
        let mut label = [0u16; 261];
        let mut flags = FILE_READ_ONLY_VOLUME;
        unsafe {
            GetVolumeInformationByHandleW(
                self.root.as_raw_handle(),
                label.as_mut_ptr(),
                label.len() as u32,
                null_mut(),
                null_mut(),
                &mut flags,
                null_mut(),
                0,
            );
        }
        (
            wob_disk::windows::text(&label),
            flags & FILE_READ_ONLY_VOLUME == 0,
        )
    }

    /// Windows reads its settings again when it opens the drive the next time. What is not saved yet, it saves first.
    fn open_again(self) -> Result<()> {
        // Our own open folder would keep the old settings in use.
        drop(self.root);
        enable_privilege("SeManageVolumePrivilege", "open the drive again")?;
        ensure!(
            let_go(self.letter) && open_root(self.letter).is_ok(),
            "a program still uses the drive. The setting is saved: restart Windows to finish"
        );
        Ok(())
    }
}

/// Only when no program uses the drive. A dismount without the lock works anyway, and then nobody can open the drive until
/// that program ends.
fn let_go(letter: char) -> bool {
    let Ok(volume) = OpenOptions::new()
        .read(true)
        .open(format!(r"\\.\{letter}:"))
    else {
        return false;
    };
    // Windows itself can look at a file for a moment.
    (0..20).any(|n| {
        sleep(Duration::from_millis(if n == 0 { 0 } else { 250 }));
        fs_control(&volume, FSCTL_LOCK_VOLUME, &[], &mut []).0 == 0
    }) && fs_control(&volume, FSCTL_DISMOUNT_VOLUME, &[], &mut []).0 == 0
}

fn open_root(letter: char) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(format!(r"{letter}:\"))
}

fn is_internal(disk: &File) -> bool {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut said = [0u8; 1024];
    let asked = request(
        disk,
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some((&query, size_of_val(&query))),
        Some((&mut said, 1024)),
        "",
    );
    let bus = offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType);
    let bus = i32::from_le_bytes(said[bus..bus + 4].try_into().expect("4 bytes"));
    asked.is_ok()
        && said[offset_of!(STORAGE_DEVICE_DESCRIPTOR, RemovableMedia)] == 0
        && ![BusTypeUsb, BusType1394, BusTypeSd].contains(&bus)
}

fn key(uuid: &str) -> String {
    format!(r"SYSTEM\CurrentControlSet\Services\btrfs\{uuid}")
}

fn set_read_only(uuid: &str, value: u32) -> Result<()> {
    let error = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            wide(&key(uuid)).as_ptr(),
            wide(READ_ONLY).as_ptr(),
            REG_DWORD,
            (&raw const value).cast(),
            4,
        )
    };
    ensure!(
        error == 0,
        "Windows did not save the setting (error {error})"
    );
    Ok(())
}

pub fn drives() -> Vec<Drive> {
    volumes()
        .filter(Volume::can_be_shared)
        .map(|volume| {
            let (label, on) = volume.label_and_mode();
            Drive {
                label,
                letter: volume.letter,
                // A copy of the file on another drive has the wrong UUID.
                linux: fs::read_to_string(format!(r"{}:\{MARK}", volume.letter))
                    .is_ok_and(|note| note.contains(&volume.uuid)),
                on,
                uuid: volume.uuid,
            }
        })
        .collect()
}

pub fn on(uuid: &str) -> Result<()> {
    let uuid = &uuid.to_lowercase();
    let drive = drives()
        .into_iter()
        .find(|drive| drive.uuid == *uuid)
        .with_context(|| format!("no internal btrfs drive of this PC has the UUID {uuid}"))?;
    ensure!(
        drive.linux,
        "set up Linux first, or files can get lost when it hibernates. The guide of WoB Manager says how"
    );
    set_read_only(uuid, 0)?;
    open_again(uuid)
}

/// It asks nothing of the drive, so it also works when that one or its file is gone.
pub fn off(uuid: &str) -> Result<()> {
    let uuid = &uuid.to_lowercase();
    ensure!(
        number(&key(uuid), READ_ONLY).is_some(),
        "Windows never wrote to a drive with the UUID {uuid}"
    );
    set_read_only(uuid, 1)?;
    open_again(uuid)
}

fn open_again(uuid: &str) -> Result<()> {
    volumes()
        .find(|volume| volume.uuid == uuid)
        .map_or(Ok(()), Volume::open_again)
}
