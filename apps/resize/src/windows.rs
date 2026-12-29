//! The Windows calls: the btrfs driver, the volume and the partition table.

use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    mem::{size_of, zeroed},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr::null_mut,
};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::{
    Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_TRAVERSE},
    System::Ioctl::{DISK_GROW_PARTITION, IOCTL_DISK_GROW_PARTITION},
};
use wob_disk::{
    superblock::{self, Superblock},
    windows::{Layout, bytes, correct_table, enable_privilege, open_disk, read_at, request},
};

use crate::{
    driver::{self, Balance, Device},
    rules::{Place, State},
};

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

/// A btrfs volume, such as `C:`, and the driver that runs it.
pub struct Volume {
    pub drive: String,
    root: File,
}

impl Volume {
    pub fn open(drive: &str) -> Result<Self> {
        let letter = drive.trim_end_matches(['\\', ':']);
        ensure!(
            letter.len() == 1 && letter.chars().all(|c| c.is_ascii_alphabetic()),
            "{drive} is not a drive, such as C:"
        );
        let drive = format!("{}:", letter.to_ascii_uppercase());
        let root = OpenOptions::new()
            .access_mode(FILE_TRAVERSE | FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(format!(r"{drive}\"))
            .with_context(|| format!("open {drive}"))?;
        // The driver asks for it before a resize, and an administrator has to turn it on first.
        enable_privilege(
            "SeManageVolumePrivilege",
            "get the right to change volumes (run as administrator)",
        )?;
        Ok(Self { drive, root })
    }

    /// Sends a request to the driver. Returns its status, and how many bytes came back.
    fn ask(&self, code: u32, input: &[u8], output: &mut [u8]) -> (i32, usize) {
        let mut io = IoStatus {
            status: 0,
            information: 0,
        };
        let status = unsafe {
            NtFsControlFile(
                self.root.as_raw_handle(),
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

    /// Asks with a larger answer each time, as long as the driver says it has more.
    fn ask_all(&self, code: u32, what: &str) -> Result<Vec<u8>> {
        let mut size = 4096;
        loop {
            let mut output = vec![0; size];
            match self.ask(code, &[], &mut output) {
                (driver::STATUS_BUFFER_OVERFLOW, _) if size < 1 << 20 => size *= 4,
                (status, _) if status >= 0 => return Ok(output),
                (status, _) => bail!(
                    "{}: the driver refused to {what} (status {status:#010x}). Is it btrfs?",
                    self.drive
                ),
            }
        }
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        let answer = self.ask_all(driver::GET_DEVICES, "list its partitions")?;
        driver::devices(&answer).context("the driver gave a strange list of partitions")
    }

    pub fn used_on(&self, device: u64) -> Result<u64> {
        let answer = self.ask_all(driver::GET_USAGE, "say how full it is")?;
        driver::used_on(&answer, device).context("the driver gave a strange usage")
    }

    pub fn fsid(&self) -> Result<[u8; 16]> {
        let mut id = [0; 16];
        let (status, _) = self.ask(driver::GET_UUID, &[], &mut id);
        ensure!(
            status >= 0,
            "the driver did not give the id of {}",
            self.drive
        );
        Ok(id)
    }

    pub fn balance(&self) -> Result<Balance> {
        let mut answer = vec![0; 1024];
        let (status, _) = self.ask(driver::QUERY_BALANCE, &[], &mut answer);
        ensure!(
            status >= 0,
            "the driver did not say how far it is (status {status:#010x})"
        );
        driver::balance(&answer).context("the driver gave a strange answer")
    }

    /// Returns true when the driver has started to move data, and false when it is done already.
    pub fn resize(&self, device: u64, size: u64) -> Result<bool> {
        let (status, _) = self.ask(driver::RESIZE, &driver::resize(device, size), &mut []);
        match status {
            driver::STATUS_SUCCESS => Ok(false),
            driver::STATUS_MORE_PROCESSING_REQUIRED => Ok(true),
            driver::STATUS_DEVICE_NOT_READY => bail!(
                "the driver can't shrink {} below {size} bytes: Windows uses a file past that point as \
                 memory, and the driver can't move it. Turn off the page file, hibernation \
                 (powercfg /h off) and memory dumps (Startup and Recovery: none), and restart. Then \
                 delete C:\\DumpStack.log.tmp if it is there, restart once more, and try again",
                self.drive
            ),
            status => bail!(
                "the driver refused to make {} {size} bytes (status {status:#010x})",
                self.drive
            ),
        }
    }

    /// Makes the driver write all it holds, the new size included.
    pub fn save(&self) -> Result<()> {
        let volume = OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!(r"\\.\{}", self.drive))?;
        volume
            .sync_all()
            .with_context(|| format!("save {}", self.drive))
    }
}

/// The one device of the volume. A btrfs on several partitions is refused later, by the rules.
pub fn state(volume: &Volume) -> Result<(State, Device)> {
    let devices = volume.devices()?;
    let device = *devices.first().context("the driver lists no partition")?;
    ensure!(
        !device.missing,
        "a partition of {} is missing",
        volume.drive
    );
    ensure!(!device.readonly, "{} can only be read", volume.drive);
    let used = volume.used_on(device.id)?;
    let file = open_disk(device.disk, false).context("open the disk")?;
    let layout = Layout::read(&file)?;
    ensure!(
        layout.is_gpt(),
        "disk {} has an old partition table (MBR). wob-resize only works with GPT",
        device.disk
    );
    let others = places(&layout);
    let partition = *others
        .iter()
        .find(|p| p.number == device.partition)
        .with_context(|| format!("partition {} is not in the table", device.partition))?;
    ensure!(
        device.max_size == partition.size,
        "the driver sees {} bytes for partition {}, but the table says {} bytes. Restart Windows first",
        device.max_size,
        partition.number,
        partition.size
    );
    let state = State {
        drive: volume.drive.clone(),
        disk: device.disk,
        partition,
        file_system: device.size,
        used,
        others,
        usable_end: layout.usable().1,
        devices: devices.len() as u64,
    };
    // The partition we may change must hold the file system the driver runs.
    ensure!(
        superblock_on_disk(&state)?.fsid == volume.fsid()?,
        "partition {} does not hold the btrfs of {}",
        partition.number,
        volume.drive
    );
    Ok((state, device))
}

fn places(layout: &Layout) -> Vec<Place> {
    layout
        .entries()
        .filter(|e| e.PartitionLength > 0)
        .map(|e| Place {
            number: e.PartitionNumber,
            start: e.StartingOffset as u64,
            size: e.PartitionLength as u64,
            id: bytes(unsafe { e.Anonymous.Gpt.PartitionId }),
        })
        .collect()
}

/// What the first superblock on the disk says, read past the driver.
pub fn superblock_on_disk(state: &State) -> Result<Superblock> {
    let mut file = open_disk(state.disk, false).context("open the disk")?;
    let block = read_at(
        &mut file,
        state.partition.start + superblock::AT,
        superblock::SIZE,
    )?;
    Superblock::parse(&block)
}

/// Keeps a copy of the partition table, for wob-install or sgdisk.
pub fn save_table(state: &State, folder: Option<&Path>) -> Result<PathBuf> {
    if let Some(folder) = folder {
        return wob_disk::windows::save_table(state.disk, folder);
    }
    let data = std::env::var_os("ProgramData").context("Windows has no ProgramData folder")?;
    wob_disk::windows::save_table(state.disk, &Path::new(&data).join("WindowsOnBtrfs"))
}

/// Gives the partition a new size. Its start stays. Returns the partitions as they are after.
pub fn set_partition_size(state: &State, size: u64) -> Result<Vec<Place>> {
    let mut file = open_disk(state.disk, true).context("open the disk")?;
    let mut change: DISK_GROW_PARTITION = unsafe { zeroed() };
    change.PartitionNumber = state.partition.number;
    change.BytesToGrow = size as i64 - state.partition.size as i64;
    request::<_, ()>(
        &file,
        IOCTL_DISK_GROW_PARTITION,
        Some((&change, size_of::<DISK_GROW_PARTITION>())),
        None,
        "change the size of the partition",
    )?;
    correct_table(&mut file)?;
    Ok(places(&*Layout::read(&file)?))
}
