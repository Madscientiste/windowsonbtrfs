//! The Windows calls: disks, volumes, the driver and the firmware's boot list.

use std::{
    ffi::c_void,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    mem::{offset_of, size_of, zeroed},
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    thread::sleep,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ENVVAR_NOT_FOUND, ERROR_SERVICE_ALREADY_RUNNING,
            ERROR_SERVICE_EXISTS, GetLastError, HANDLE,
        },
        Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
        },
        Storage::FileSystem::{
            DeleteVolumeMountPointW, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose,
            GetVolumePathNamesForVolumeNameW, QueryDosDeviceW, SetVolumeMountPointW,
        },
        System::{
            Com::CoCreateGuid,
            IO::DeviceIoControl,
            Ioctl::*,
            Registry::{HKEY_LOCAL_MACHINE, REG_DWORD, RegSetKeyValueW},
            Services::*,
            Threading::{GetCurrentProcess, OpenProcessToken},
            WindowsProgramming::{
                GetFirmwareEnvironmentVariableW, SetFirmwareEnvironmentVariableExW,
            },
        },
    },
    core::GUID,
};

use crate::{
    content::{Content, purpose},
    firmware::{self, BootPartition},
    gpt,
    plan::{Disk, New, Partition, Plan, Role},
};

const BOOT_TYPE: GUID = GUID::from_u128(0xc12a7328_f81f_11d2_ba4b_00a0c93ec93b);
const RESERVED_TYPE: GUID = GUID::from_u128(0xe3c9e316_0b5c_4db8_817d_f92df00215ae);
const DATA_TYPE: GUID = GUID::from_u128(0xebd0a0a2_b9e5_4433_87c0_68b6b72699c7);
const MAX_PARTITIONS: usize = 128;

pub struct Made {
    pub role: Role,
    pub number: u32,
    pub start: u64,
    pub size: u64,
    pub sector: u64,
    pub id: [u8; 16],
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn check(ok: i32, what: &str) -> Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error()).context(what.to_owned());
    }
    Ok(())
}

fn bytes(guid: GUID) -> [u8; 16] {
    let mut all = [0; 16];
    all[..4].copy_from_slice(&guid.data1.to_le_bytes());
    all[4..6].copy_from_slice(&guid.data2.to_le_bytes());
    all[6..8].copy_from_slice(&guid.data3.to_le_bytes());
    all[8..].copy_from_slice(&guid.data4);
    all
}

fn type_number(guid: GUID) -> u128 {
    let rest = u64::from_be_bytes(guid.data4);
    (u128::from(guid.data1) << 96)
        | (u128::from(guid.data2) << 80)
        | (u128::from(guid.data3) << 64)
        | u128::from(rest)
}

fn text(name: &[u16]) -> String {
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end])
}

fn new_guid() -> Result<GUID> {
    let mut guid = GUID::from_u128(0);
    ensure!(
        unsafe { CoCreateGuid(&mut guid) } == 0,
        "no new partition number"
    );
    Ok(guid)
}

/// Sends one request to a disk or a volume. Returns how many bytes came back.
fn request<I: ?Sized, O>(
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
struct Layout {
    header: DRIVE_LAYOUT_INFORMATION_EX,
    more: [PARTITION_INFORMATION_EX; MAX_PARTITIONS - 1],
}

impl Layout {
    fn read(file: &File) -> Result<Box<Self>> {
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

    fn write(&self, file: &File) -> Result<()> {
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

    fn slot(&mut self, index: usize) -> &mut PARTITION_INFORMATION_EX {
        if index == 0 {
            &mut self.header.PartitionEntry[0]
        } else {
            &mut self.more[index - 1]
        }
    }

    fn entries(&self) -> impl Iterator<Item = &PARTITION_INFORMATION_EX> {
        self.header
            .PartitionEntry
            .iter()
            .chain(&self.more)
            .take(self.header.PartitionCount as usize)
    }

    fn is_gpt(&self) -> bool {
        self.header.PartitionStyle == PARTITION_STYLE_GPT as u32
    }

    /// Start, size and unique number of each partition.
    fn summary(&self) -> Vec<(i64, i64, [u8; 16])> {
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
}

fn open_disk(number: u32, write: bool) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(write)
        .open(format!(r"\\.\PhysicalDrive{number}"))
}

/// The number of the disk and of the partition that hold a volume, such as `\\.\C:`.
fn place_of(volume: &str) -> Option<(u32, u32)> {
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
    Some((place.DeviceNumber, place.PartitionNumber))
}

/// The top folder of the USB stick. This program is in its `wob` folder.
pub fn stick() -> Result<PathBuf> {
    let program = std::env::current_exe()?;
    let root = program
        .parent()
        .and_then(Path::parent)
        .context("the program is not on the stick")?;
    ensure!(
        root.parent().is_none(),
        "the program must be in the stick's wob folder"
    );
    Ok(root.to_owned())
}

pub fn disks() -> Result<Vec<Disk>> {
    let stick = stick().ok().and_then(|root| {
        let letter = root.to_str()?.trim_end_matches('\\');
        place_of(&format!(r"\\.\{letter}"))
    });
    let mut disks = vec![];
    for number in 0..64 {
        // An empty card reader is a disk too, and it can't be read.
        let Ok(mut file) = open_disk(number, false) else {
            continue;
        };
        let mut geometry: DISK_GEOMETRY_EX = unsafe { zeroed() };
        if request::<(), _>(
            &file,
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            None,
            Some((&mut geometry, size_of::<DISK_GEOMETRY_EX>())),
            "",
        )
        .is_err()
        {
            continue;
        }
        let layout = Layout::read(&file)?;
        let gpt = layout.is_gpt();
        let partitions = layout
            .entries()
            .filter(|entry| entry.PartitionLength > 0)
            .map(|entry| {
                let start = entry.StartingOffset as u64;
                let found =
                    Content::find(|at, size| read_at(&mut file, start.checked_add(at)?, size).ok());
                let (name, purpose) = if gpt {
                    let entry = unsafe { entry.Anonymous.Gpt };
                    (text(&entry.Name), purpose(type_number(entry.PartitionType)))
                } else {
                    (String::new(), "")
                };
                Partition {
                    number: entry.PartitionNumber,
                    start,
                    size: entry.PartitionLength as u64,
                    content: found.system.into(),
                    label: found.label,
                    name,
                    purpose: purpose.into(),
                }
            })
            .collect();
        let usable = if gpt {
            let gpt = unsafe { layout.header.Anonymous.Gpt };
            let start = gpt.StartingUsableOffset as u64;
            (start, start + gpt.UsableLength as u64)
        } else {
            (0, 0)
        };
        disks.push(Disk {
            number,
            model: model(&file).unwrap_or_default(),
            size: geometry.DiskSize as u64,
            gpt,
            usable,
            is_stick: stick.is_some_and(|(disk, _)| disk == number),
            partitions,
        });
    }
    Ok(disks)
}

fn read_at(file: &mut File, start: u64, size: usize) -> Result<Vec<u8>> {
    let mut data = vec![0; size];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut data)?;
    Ok(data)
}

fn model(file: &File) -> Option<String> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut data = [0u8; 1024];
    request(
        file,
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some((&query, size_of_val(&query))),
        Some((&mut data, 1024)),
        "",
    )
    .ok()?;
    let field = offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductIdOffset);
    let start = u32::from_le_bytes(data[field..field + 4].try_into().ok()?) as usize;
    let name = data
        .get(start..)
        .filter(|_| start > 0)?
        .split(|&b| b == 0)
        .next()?;
    Some(String::from_utf8_lossy(name).trim().to_owned())
}

/// Adds the new partitions. The others keep their place, their size and their number.
pub fn write_partitions(disk: &Disk, plan: &Plan) -> Result<Vec<Made>> {
    let mut file = open_disk(disk.number, true).context("open the disk")?;
    if plan.erase {
        let mut create: CREATE_DISK = unsafe { zeroed() };
        create.PartitionStyle = PARTITION_STYLE_GPT;
        create.Anonymous.Gpt = CREATE_DISK_GPT {
            DiskId: new_guid()?,
            MaxPartitionCount: MAX_PARTITIONS as u32,
        };
        request::<_, ()>(
            &file,
            IOCTL_DISK_CREATE_DISK,
            Some((&create, size_of::<CREATE_DISK>())),
            None,
            "erase the disk",
        )?;
        update(&file)?;
    }
    let mut layout = Layout::read(&file)?;
    ensure!(layout.is_gpt(), "the disk has no new partition table (GPT)");
    let before = layout.summary();

    // What an old partition left in the free space must not come back as a volume.
    for new in &plan.new {
        file.seek(SeekFrom::Start(new.start))?;
        file.write_all(&vec![0; 1 << 20])
            .context("clear the free space")?;
    }
    for new in &plan.new {
        let count = layout.header.PartitionCount as usize;
        ensure!(
            count < MAX_PARTITIONS,
            "the disk already has {MAX_PARTITIONS} partitions"
        );
        *layout.slot(count) = entry(new)?;
        layout.header.PartitionCount += 1;
    }
    layout.write(&file)?;

    let after = Layout::read(&file)?;
    let now = after.summary();
    ensure!(
        before.iter().all(|old| now.contains(old)),
        "a partition that was there before has changed"
    );
    let sector = correct_table(&mut file)?;
    plan.new
        .iter()
        .map(|new| {
            let made = after
                .entries()
                .find(|e| e.StartingOffset as u64 == new.start)
                .context("a new partition is missing")?;
            Ok(Made {
                role: new.role,
                number: made.PartitionNumber,
                start: new.start,
                size: new.size,
                sector,
                id: bytes(unsafe { made.Anonymous.Gpt.PartitionId }),
            })
        })
        .collect()
}

/// Removes what `write_partitions` added, after an installation that failed.
pub fn remove_partitions(disk: u32, ids: &[[u8; 16]]) -> Result<()> {
    let mut file = open_disk(disk, true).context("open the disk")?;
    let mut layout = Layout::read(&file)?;
    let all: Vec<_> = layout.entries().copied().collect();
    let mut count = 0;
    for old in &all {
        if ids.contains(&bytes(unsafe { old.Anonymous.Gpt.PartitionId })) {
            continue;
        }
        *layout.slot(count) = *old;
        count += 1;
    }
    layout.header.PartitionCount = count as u32;
    layout.write(&file)?;
    correct_table(&mut file)?;
    Ok(())
}

/// Windows can write a wrong table on a disk that Linux partitioned. Returns the disk's sector size.
fn correct_table(file: &mut File) -> Result<u64> {
    let mut geometry: DISK_GEOMETRY_EX = unsafe { zeroed() };
    request::<(), _>(
        file,
        IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
        None,
        Some((&mut geometry, size_of::<DISK_GEOMETRY_EX>())),
        "read the disk",
    )?;
    let sector = u64::from(geometry.Geometry.BytesPerSector);
    let header = read_at(file, sector, sector as usize)?;
    let corrected = gpt::correction(&header, |at, size| read_at(file, at * sector, size))?;
    if let Some(header) = corrected {
        file.seek(SeekFrom::Start(sector))?;
        file.write_all(&header)
            .context("correct the partition table")?;
    }
    Ok(sector)
}

fn entry(new: &New) -> Result<PARTITION_INFORMATION_EX> {
    let mut entry: PARTITION_INFORMATION_EX = unsafe { zeroed() };
    entry.PartitionStyle = PARTITION_STYLE_GPT;
    entry.StartingOffset = new.start as i64;
    entry.PartitionLength = new.size as i64;
    entry.RewritePartition = true;
    let mut name = [0; 36];
    let (kind, text) = match new.role {
        Role::Boot => (BOOT_TYPE, "WindowsOnBtrfs boot"),
        Role::Reserved => (RESERVED_TYPE, "Microsoft reserved"),
        Role::Windows => (DATA_TYPE, "WindowsOnBtrfs"),
    };
    for (to, from) in name.iter_mut().zip(text.encode_utf16()) {
        *to = from;
    }
    entry.Anonymous.Gpt = PARTITION_INFORMATION_GPT {
        PartitionType: kind,
        PartitionId: new_guid()?,
        Attributes: 0,
        Name: name,
    };
    Ok(entry)
}

fn update(file: &File) -> Result<()> {
    request::<(), ()>(
        file,
        IOCTL_DISK_UPDATE_PROPERTIES,
        None,
        None,
        "read the partitions again",
    )
    .map(drop)
}

/// All volumes, as `\\?\Volume{...}\`.
fn volumes() -> Vec<String> {
    let mut name = [0u16; 64];
    let mut found = vec![];
    unsafe {
        let search = FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32);
        if search.is_null() || search as isize == -1 {
            return found;
        }
        loop {
            let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            found.push(String::from_utf16_lossy(&name[..end]));
            if FindNextVolumeW(search, name.as_mut_ptr(), name.len() as u32) == 0 {
                break;
            }
        }
        FindVolumeClose(search);
    }
    found
}

/// Windows finds new volumes in its own time.
fn wait_for<T>(what: &str, mut find: impl FnMut() -> Option<T>) -> Result<T> {
    for _ in 0..150 {
        if let Some(found) = find() {
            return Ok(found);
        }
        sleep(Duration::from_millis(200));
    }
    bail!("{what} did not appear")
}

fn set_letter(volume: &str, letter: &str) -> Result<()> {
    let (root, volume) = (wide(&format!(r"{letter}\")), wide(volume));
    let mut old = [0u16; 256];
    let mut size = 0;
    unsafe {
        // A volume can have one letter only.
        if GetVolumePathNamesForVolumeNameW(
            volume.as_ptr(),
            old.as_mut_ptr(),
            old.len() as u32,
            &mut size,
        ) != 0
            && old[0] != 0
        {
            DeleteVolumeMountPointW(old.as_ptr());
        }
        DeleteVolumeMountPointW(root.as_ptr());
        check(
            SetVolumeMountPointW(root.as_ptr(), volume.as_ptr()),
            &format!("give the letter {letter}"),
        )
    }
}

pub fn give_letter(disk: u32, partition: u32, letter: &str) -> Result<()> {
    let volume = wait_for("the new partition", || {
        volumes()
            .into_iter()
            .find(|volume| place_of(volume.trim_end_matches('\\')) == Some((disk, partition)))
    })?;
    set_letter(&volume, letter)
}

/// The id of the btrfs that is now on a partition.
pub fn btrfs_id(disk: u32, partition: &Made) -> Result<String> {
    let mut file = open_disk(disk, false)?;
    let superblock = read_at(&mut file, partition.start + (64 << 10), 4096)?;
    ensure!(
        &superblock[64..72] == b"_BHRfS_M",
        "the partition was not formatted as btrfs"
    );
    let mut id = String::new();
    for (i, byte) in superblock[32..48].iter().enumerate() {
        if [4, 6, 8, 10].contains(&i) {
            id.push('-');
        }
        id += &format!("{byte:02x}");
    }
    Ok(id)
}

/// Our driver makes a volume of its own for a btrfs disk. Gives it the letter of the bare partition.
pub fn mount_btrfs(id: &str, letter: &str) -> Result<()> {
    let device = format!(r"\Device\Btrfs{{{id}}}");
    wait_for("the btrfs volume", || {
        let volume = volumes()
            .into_iter()
            .find(|volume| device_of(volume).is_some_and(|d| d.eq_ignore_ascii_case(&device)));
        let Some(volume) = volume else {
            // Fails until the driver has seen the disk.
            announce(&device).ok();
            return None;
        };
        set_letter(&volume, letter).ok()?;
        // On a second try the driver runs during the format, and mounts the disk before it may write to it.
        let probe = format!(r"{letter}\wob-probe");
        if fs::write(&probe, "").is_err() {
            dismount(letter).ok();
            return None;
        }
        fs::remove_file(probe).ok()
    })
    .map(|_| ())
}

/// Tells Windows' list of volumes about a new one. In a normal Windows, installing the driver does that.
fn announce(device: &str) -> Result<()> {
    const VOLUME_ARRIVED: u32 = 0x006d_402c; // IOCTL_MOUNTMGR_VOLUME_ARRIVAL_NOTIFICATION
    let name: Vec<u16> = device.encode_utf16().collect();
    let mut message = vec![(name.len() * 2) as u16];
    message.extend(name);
    let manager = OpenOptions::new()
        .read(true)
        .open(r"\\.\MountPointManager")
        .context("open the list of volumes")?;
    let input = Some((&message[..], message.len() * 2));
    request::<_, ()>(
        &manager,
        VOLUME_ARRIVED,
        input,
        None,
        "announce the btrfs volume",
    )?;
    Ok(())
}

/// The kernel's name of a volume, such as `\Device\HarddiskVolume3`.
fn device_of(volume: &str) -> Option<String> {
    let name = volume.strip_prefix(r"\\?\")?.trim_end_matches('\\');
    let mut device = [0u16; 256];
    let size = unsafe {
        QueryDosDeviceW(
            wide(name).as_ptr(),
            device.as_mut_ptr(),
            device.len() as u32,
        )
    };
    let end = device.iter().position(|&c| c == 0)?;
    (size > 0).then(|| String::from_utf16_lossy(&device[..end]))
}

pub fn flush(letter: &str) -> Result<()> {
    let volume = OpenOptions::new()
        .read(true)
        .write(true)
        .open(format!(r"\\.\{letter}"))?;
    volume.sync_all().with_context(|| format!("save {letter}"))
}

/// Makes Windows let go of a volume, whatever still uses it.
pub fn dismount(letter: &str) -> Result<()> {
    let volume = OpenOptions::new()
        .read(true)
        .write(true)
        .open(format!(r"\\.\{letter}"))?;
    request::<(), ()>(&volume, FSCTL_DISMOUNT_VOLUME, None, None, "let go of the volume")?;
    unsafe { DeleteVolumeMountPointW(wide(&format!(r"{letter}\")).as_ptr()) };
    Ok(())
}

/// Writes a setting of the driver in the small Windows, for all disks or for the file system `id`.
fn set_driver_option(id: &str, name: &str, value: u32) -> Result<()> {
    let key = format!(r"SYSTEM\CurrentControlSet\Services\btrfs\{id}");
    let error = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            wide(key.trim_end_matches('\\')).as_ptr(),
            wide(name).as_ptr(),
            REG_DWORD,
            std::ptr::from_ref(&value).cast(),
            size_of::<u32>() as u32,
        )
    };
    ensure!(
        error == 0,
        "could not write the driver's setting {name}: error {error}"
    );
    Ok(())
}

/// Starts our btrfs driver in the small Windows that runs now. It may only write to the file system `id`.
pub fn start_driver(driver: &Path, id: &str) -> Result<()> {
    // After a failed installation the driver still runs, and Windows keeps its file open.
    let copy = Path::new(r"X:\Windows\System32\drivers\btrfs.sys");
    if !copy.exists() {
        fs::copy(driver, copy).context("copy the driver")?;
    }
    let (name, path) = (wide("btrfs"), wide(r"system32\drivers\btrfs.sys"));
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_ALL_ACCESS);
        ensure!(!manager.is_null(), "no service manager");
        let mut service = CreateServiceW(
            manager,
            name.as_ptr(),
            name.as_ptr(),
            SERVICE_ALL_ACCESS,
            SERVICE_KERNEL_DRIVER,
            SERVICE_DEMAND_START,
            SERVICE_ERROR_NORMAL,
            path.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
        );
        if service.is_null() && GetLastError() == ERROR_SERVICE_EXISTS {
            service = OpenServiceW(manager, name.as_ptr(), SERVICE_ALL_ACCESS);
        }
        // The small Windows can't set up new devices, so the driver has to make its volumes itself.
        set_driver_option("", "NoPNP", 1)?;
        // A Linux on this computer may use btrfs too.
        set_driver_option("", "Readonly", 1)?;
        set_driver_option(id, "Readonly", 0)?;
        let started = StartServiceW(service, 0, null());
        if started == 0 && GetLastError() != ERROR_SERVICE_ALREADY_RUNNING {
            return Err(io::Error::last_os_error()).context("start the btrfs driver");
        }
        CloseServiceHandle(service);
        CloseServiceHandle(manager);
    }
    Ok(())
}

const FIRMWARE: &str = "{8BE4DF61-93CA-11D2-AA0D-00E098032B8C}";

fn read_variable(name: &str) -> Result<Option<Vec<u8>>> {
    let mut data = vec![0; 4096];
    let count = unsafe {
        GetFirmwareEnvironmentVariableW(
            wide(name).as_ptr(),
            wide(FIRMWARE).as_ptr(),
            data.as_mut_ptr().cast(),
            4096,
        )
    };
    if count == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_ENVVAR_NOT_FOUND as i32) {
            return Ok(None);
        }
        return Err(error).with_context(|| format!("read {name}"));
    }
    data.truncate(count as usize);
    Ok(Some(data))
}

fn write_variable(name: &str, data: &[u8]) -> Result<()> {
    const KEPT_FOR_ALL: u32 = 7;
    let ok = unsafe {
        SetFirmwareEnvironmentVariableExW(
            wide(name).as_ptr(),
            wide(FIRMWARE).as_ptr(),
            data.as_ptr().cast(),
            data.len() as u32,
            KEPT_FOR_ALL,
        )
    };
    check(ok, &format!("write {name}"))
}

fn allow_firmware_access() -> Result<()> {
    unsafe {
        let mut token: HANDLE = null_mut();
        check(
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token),
            "open our own rights",
        )?;
        let mut wanted: TOKEN_PRIVILEGES = zeroed();
        wanted.PrivilegeCount = 1;
        wanted.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        let found = LookupPrivilegeValueW(
            null(),
            wide("SeSystemEnvironmentPrivilege").as_ptr(),
            &mut wanted.Privileges[0].Luid,
        );
        let set = AdjustTokenPrivileges(token, 0, &wanted, 0, null_mut(), null_mut());
        CloseHandle(token);
        check(found & set, "get the right to change the boot list")
    }
}

/// Puts our entry first in the firmware's boot list. All other entries stay.
pub fn add_boot_entry(name: &str, partition: &BootPartition, file: &str) -> Result<()> {
    allow_firmware_access()?;
    let order = read_variable("BootOrder")?.unwrap_or_default();
    for number in 0..0x1000 {
        let variable = format!("Boot{number:04X}");
        if read_variable(&variable)?.is_none() {
            write_variable(&variable, &firmware::entry(name, partition, file))?;
            return write_variable("BootOrder", &firmware::order_with(number, &order));
        }
    }
    bail!("the firmware's boot list is full")
}
