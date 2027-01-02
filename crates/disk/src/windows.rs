//! Windows' calls for disks and their partition tables.

use std::{
    ffi::c_void,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    mem::{size_of, zeroed},
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

use anyhow::{Context, Result, ensure};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE},
        Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::*,
            Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
    core::GUID,
};

use crate::{backup, gpt};

/// `ObjectName` of our driver's service. Windows decides from it which filters a disk gets, and packaged apps such as
/// Windows Terminal need one of them. system/driver/store-apps.md says why it is this one.
pub const DRIVER_OBJECT: &str = r"\FileSystem\CsvFs";
/// On the boot partition.
pub const LOADER_FOLDER: &str = r"\EFI\WindowsOnBtrfs";
/// The type of a boot partition.
pub const BOOT_TYPE: GUID = GUID::from_u128(0xc12a7328_f81f_11d2_ba4b_00a0c93ec93b);
pub const MAX_PARTITIONS: usize = 128;
/// From ntddk.h: a disk, not a CD.
const FILE_DEVICE_DISK: u32 = 7;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn check(ok: i32, what: &str) -> Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error()).context(what.to_owned());
    }
    Ok(())
}

pub fn bytes(guid: GUID) -> [u8; 16] {
    let mut all = [0; 16];
    all[..4].copy_from_slice(&guid.data1.to_le_bytes());
    all[4..6].copy_from_slice(&guid.data2.to_le_bytes());
    all[6..8].copy_from_slice(&guid.data3.to_le_bytes());
    all[8..].copy_from_slice(&guid.data4);
    all
}

pub fn type_number(guid: GUID) -> u128 {
    let rest = u64::from_be_bytes(guid.data4);
    (u128::from(guid.data1) << 96)
        | (u128::from(guid.data2) << 80)
        | (u128::from(guid.data3) << 64)
        | u128::from(rest)
}

pub fn text(name: &[u16]) -> String {
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end])
}

/// Sends one request to a disk or a volume. Returns how many bytes came back.
pub fn request<I: ?Sized, O: ?Sized>(
    file: &File,
    code: u32,
    input: Option<(&I, usize)>,
    output: Option<(&mut O, usize)>,
    what: &str,
) -> Result<usize> {
    let (input, input_size) = input.map_or((null(), 0), |(data, size)| {
        (std::ptr::from_ref(data).cast::<c_void>(), size)
    });
    let (output, output_size) = output.map_or((null_mut(), 0), |(data, size)| {
        (std::ptr::from_mut(data).cast::<c_void>(), size)
    });
    let mut count = 0;
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            code,
            input,
            input_size as u32,
            output,
            output_size as u32,
            &mut count,
            null_mut(),
        )
    };
    check(ok, what)?;
    Ok(count as usize)
}

/// Windows' partition table: a header that has room for one partition, and the others after it.
#[repr(C)]
pub struct Layout {
    pub header: DRIVE_LAYOUT_INFORMATION_EX,
    pub more: [PARTITION_INFORMATION_EX; MAX_PARTITIONS - 1],
}

impl Layout {
    pub fn read(file: &File) -> Result<Box<Self>> {
        let mut layout: Box<Self> = Box::new(unsafe { zeroed() });
        request::<(), _>(
            file,
            IOCTL_DISK_GET_DRIVE_LAYOUT_EX,
            None,
            Some((&mut *layout, size_of::<Self>())),
            "read the partitions",
        )?;
        Ok(layout)
    }

    pub fn write(&self, file: &File) -> Result<()> {
        let size = size_of::<DRIVE_LAYOUT_INFORMATION_EX>()
            + size_of::<PARTITION_INFORMATION_EX>()
                * (self.header.PartitionCount as usize).saturating_sub(1);
        request::<_, ()>(
            file,
            IOCTL_DISK_SET_DRIVE_LAYOUT_EX,
            Some((self, size)),
            None,
            "write the partitions",
        )?;
        update(file)
    }

    pub fn slot(&mut self, index: usize) -> &mut PARTITION_INFORMATION_EX {
        if index == 0 {
            &mut self.header.PartitionEntry[0]
        } else {
            &mut self.more[index - 1]
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = &PARTITION_INFORMATION_EX> {
        self.header
            .PartitionEntry
            .iter()
            .chain(&self.more)
            .take(self.header.PartitionCount as usize)
    }

    pub fn is_gpt(&self) -> bool {
        self.header.PartitionStyle == PARTITION_STYLE_GPT as u32
    }

    /// Start, size and unique number of each partition.
    pub fn summary(&self) -> Vec<(i64, i64, [u8; 16])> {
        self.entries()
            .map(|e| {
                (
                    e.StartingOffset,
                    e.PartitionLength,
                    bytes(unsafe { e.Anonymous.Gpt.PartitionId }),
                )
            })
            .collect()
    }

    /// The first and the last byte after it that partitions may use.
    pub fn usable(&self) -> (u64, u64) {
        let gpt = unsafe { self.header.Anonymous.Gpt };
        let start = gpt.StartingUsableOffset as u64;
        (start, start + gpt.UsableLength as u64)
    }
}

pub fn open_disk(number: u32, write: bool) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(write)
        .open(format!(r"\\.\PhysicalDrive{number}"))
}

/// The number of the disk and of the partition that hold a volume, such as `\\.\C:`.
pub fn place_of(volume: &str) -> Option<(u32, u32)> {
    let file = OpenOptions::new().read(true).open(volume).ok()?;
    let mut place: STORAGE_DEVICE_NUMBER = unsafe { zeroed() };
    request::<(), _>(
        &file,
        IOCTL_STORAGE_GET_DEVICE_NUMBER,
        None,
        Some((&mut place, size_of::<STORAGE_DEVICE_NUMBER>())),
        "",
    )
    .ok()?;
    // CDs have their own numbers: the first one is 0 too.
    (place.DeviceType == FILE_DEVICE_DISK).then_some((place.DeviceNumber, place.PartitionNumber))
}

/// A text in the registry of the computer.
pub fn registry_text(key: &str, name: &str) -> Result<String> {
    let mut value = [0u16; 260];
    let mut size = size_of_val(&value) as u32;
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            value.as_mut_ptr().cast(),
            &mut size,
        )
    };
    ensure!(
        error == 0,
        "Windows does not say its {name} (error {error})"
    );
    Ok(text(&value))
}

/// The partition with our boot loader, on the disk that this Windows was started from.
/// `SystemPartition` in the registry alone is not enough. When Microsoft's loader starts Windows and a partition before it was
/// deleted, it names another one: that loader counts the empty place, and Windows doesn't.
pub fn boot_partition() -> Result<String> {
    // Such as multi(0)disk(0)rdisk(0)partition(4).
    let started = registry_text(r"SYSTEM\CurrentControlSet\Control", "FirmwareBootDevice")?;
    let disk = started.split("partition(").next().unwrap_or_default();
    let (disk, _) = place_of(&format!(r"\\?\GLOBALROOT\ArcName\{disk}"))
        .with_context(|| format!("find the disk that Windows was started from, {started}"))?;
    let named = registry_text(r"SYSTEM\Setup", "SystemPartition")
        .ok()
        .and_then(|device| place_of(&format!(r"\\?\GLOBALROOT{device}")))
        .filter(|place| place.0 == disk)
        .map(|place| place.1);
    let layout = Layout::read(&open_disk(disk, false).context("open the disk")?)?;
    let boot = type_number(BOOT_TYPE);
    let path = |number| format!(r"\\?\GLOBALROOT\Device\Harddisk{disk}\Partition{number}");
    let ours: Vec<_> = layout
        .entries()
        .filter(|one| type_number(unsafe { one.Anonymous.Gpt.PartitionType }) == boot)
        .map(|one| one.PartitionNumber)
        // A Linux on the same disk can have its own.
        .filter(|one| Path::new(&format!(r"{}{LOADER_FOLDER}\loader.efi", path(*one))).exists())
        .collect();
    Ok(path(gpt::choose_boot(&ours, named)?))
}

pub fn read_at(file: &mut File, start: u64, size: usize) -> Result<Vec<u8>> {
    let mut data = vec![0; size];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut data)?;
    Ok(data)
}

/// The size of a sector and of the whole disk, in bytes.
fn geometry(file: &File) -> Result<(u64, u64)> {
    let mut geometry: DISK_GEOMETRY_EX = unsafe { zeroed() };
    request::<(), _>(
        file,
        IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
        None,
        Some((&mut geometry, size_of::<DISK_GEOMETRY_EX>())),
        "read the disk",
    )?;
    let sector = u64::from(geometry.Geometry.BytesPerSector);
    Ok((sector, geometry.DiskSize as u64))
}

/// Keeps a copy of the partition table as a new file in `folder`. Returns that file.
pub fn save_table(disk: u32, folder: &Path) -> Result<PathBuf> {
    save_table_as("partition-table", disk, folder)
}

fn save_table_as(name: &str, disk: u32, folder: &Path) -> Result<PathBuf> {
    let mut file = open_disk(disk, false).context("open the disk")?;
    let sector = geometry(&file)?.0;
    let copy = backup::save(&mut file, sector).context("save the partition table")?;
    fs::create_dir_all(folder)?;
    for number in 1.. {
        let path = folder.join(format!("{name}-disk{disk}-{number}.gpt"));
        match File::create_new(&path) {
            Ok(mut out) => {
                let written = out.write_all(&copy).and_then(|()| out.sync_all());
                if written.is_err() {
                    drop(out);
                    fs::remove_file(&path).ok();
                }
                written.context("save the partition table")?;
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error).context("save the partition table"),
        }
    }
    unreachable!("a number is always free")
}

/// Puts a copy back. Returns where the table from just before is, if that one was whole.
pub fn restore_table(disk: u32, file: &Path, replace: bool) -> Result<Option<PathBuf>> {
    let copy = fs::read(file).with_context(|| format!("read {}", file.display()))?;
    let folder = file.parent().context("the copy is in no folder")?;
    let before = save_table_as("before-restore", disk, folder);
    let mut file = open_disk(disk, true).context("open the disk")?;
    let (sector, size) = geometry(&file)?;
    backup::restore(&mut file, sector, size, &copy, replace, |file| file.sync_all())?;
    update(&file)?;
    Ok(before.ok())
}

/// Windows can write a wrong table on a disk that Linux partitioned. Returns the disk's sector size.
pub fn correct_table(file: &mut File) -> Result<u64> {
    let sector = geometry(file)?.0;
    let header = read_at(file, sector, sector as usize)?;
    let corrected = gpt::correction(&header, |at, size| read_at(file, at * sector, size))?;
    if let Some(header) = corrected {
        file.seek(SeekFrom::Start(sector))?;
        file.write_all(&header)
            .context("correct the partition table")?;
    }
    Ok(sector)
}

pub fn update(file: &File) -> Result<()> {
    request::<(), ()>(
        file,
        IOCTL_DISK_UPDATE_PROPERTIES,
        None,
        None,
        "read the partitions again",
    )
    .map(drop)
}

#[repr(C)]
struct IoStatus {
    status: isize,
    information: usize,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtFsControlFile(
        file: *mut c_void,
        event: *mut c_void,
        apc: *mut c_void,
        apc_context: *mut c_void,
        io_status: *mut IoStatus,
        code: u32,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
    ) -> i32;
}

/// Sends a request to the driver of a file system. Returns its status, and how many bytes came back.
pub fn fs_control(file: &File, code: u32, input: &[u8], output: &mut [u8]) -> (i32, usize) {
    let mut io = IoStatus {
        status: 0,
        information: 0,
    };
    let status = unsafe {
        NtFsControlFile(
            file.as_raw_handle(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut io,
            code,
            input.as_ptr().cast(),
            input.len() as u32,
            output.as_mut_ptr().cast(),
            output.len() as u32,
        )
    };
    (status, io.information)
}

/// Turns on one of the rights an administrator has but must ask for, such as `SeManageVolumePrivilege`.
pub fn enable_privilege(name: &str, what: &str) -> Result<()> {
    unsafe {
        let mut token: HANDLE = null_mut();
        check(
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token),
            "open our own rights",
        )?;
        let mut wanted: TOKEN_PRIVILEGES = zeroed();
        wanted.PrivilegeCount = 1;
        wanted.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        let found =
            LookupPrivilegeValueW(null(), wide(name).as_ptr(), &mut wanted.Privileges[0].Luid);
        let set = AdjustTokenPrivileges(token, 0, &wanted, 0, null_mut(), null_mut());
        // Windows says "ok" here too when we don't have the right.
        let refused = set != 0 && GetLastError() == ERROR_NOT_ALL_ASSIGNED;
        CloseHandle(token);
        ensure!(!refused, "{what}: run this as administrator");
        check(found & set, what)
    }
}
