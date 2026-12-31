//! Deletes a snapshot. The driver only deletes one that is empty, so every file in it has to go first.

use std::{
    fs::{self, File, OpenOptions},
    io,
    mem::{size_of, zeroed},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::ERROR_NO_MORE_FILES;
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO,
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO_EX,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_WRITE_ATTRIBUTES, FileBasicInfo,
    FileDispositionInfoEx, SetFileInformationByHandle,
};

/// A snapshot with this file in it is being deleted. It goes last, so a power cut can't leave a half snapshot that
/// looks whole.
pub const MARK: &str = "deleted-by-wob-snapshot";

/// The driver saves all deletions since the last save in one go, and Windows waits meanwhile.
const SAVE_AFTER: u64 = 2000;

pub fn remove(snapshot: &Path, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let mut permissions = fs::metadata(snapshot)?.permissions();
    if permissions.readonly() {
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "Windows has no other users to open it to"
        )]
        permissions.set_readonly(false);
        fs::set_permissions(snapshot, permissions).context("make the snapshot writable")?;
    }
    let mark = snapshot.join(MARK);
    File::create(&mark)
        .and_then(|f| f.sync_all())
        .context("mark the snapshot")?;
    // Without this file, the boot menu no longer offers the snapshot.
    let kernel = snapshot.join(r"Windows\System32\ntoskrnl.exe");
    if kernel.exists() {
        delete(&kernel)?;
    }
    let mut count = Count {
        files: 0,
        last: Instant::now(),
        progress,
    };
    empty(snapshot, Some(&mark), &mut count)?;
    delete(&mark)?;
    // The driver keeps a hidden folder "$Txf" in every snapshot. It protects that folder from us, and then says that
    // the snapshot is not empty. What stays is an empty folder of a few KB, which no list shows.
    if let Err(error) = fs::remove_dir(snapshot)
        && (error.kind() != io::ErrorKind::DirectoryNotEmpty || fs::read_dir(snapshot)?.count() > 0)
    {
        return Err(error).context("delete the empty snapshot");
    }
    crate::windows::save()
}

struct Count<'a> {
    files: u64,
    last: Instant,
    progress: &'a mut dyn FnMut(u64),
}

fn empty(folder: &Path, except: Option<&Path>, count: &mut Count) -> Result<()> {
    let entries = match fs::read_dir(folder) {
        // The driver says this about the empty folder that stands for a snapshot inside a snapshot.
        Err(error) if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) => return Ok(()),
        other => other.with_context(|| format!("read {}", folder.display()))?,
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if except == Some(&path) {
            continue;
        }
        // A link leads out of the snapshot, to files of the Windows that runs now. Only the link itself may go.
        let kind = entry.file_type()?;
        let link = kind.is_symlink()
            || entry.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        if kind.is_dir() && !link {
            empty(&path, None, count)?;
        }
        delete(&path)?;
        count.files += 1;
        if count.files.is_multiple_of(SAVE_AFTER) {
            crate::windows::save()?;
        }
        if count.last.elapsed() > Duration::from_millis(500) {
            count.last = Instant::now();
            (count.progress)(count.files);
        }
    }
    Ok(())
}

fn open(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

fn set<T>(file: &File, class: i32, info: &T) -> io::Result<()> {
    let info_at = (&raw const *info).cast();
    let ok = unsafe {
        SetFileInformationByHandle(file.as_raw_handle(), class, info_at, size_of::<T>() as u32)
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Deletes one file, link or empty folder.
fn delete(path: &Path) -> Result<()> {
    let once = || {
        let info = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
        };
        set(&open(path, DELETE)?, FileDispositionInfoEx, &info)
    };
    let mut tries = 0;
    loop {
        let Err(error) = once() else { return Ok(()) };
        tries += 1;
        if tries == 1 {
            // Windows refuses to delete a read-only file.
            let mut info: FILE_BASIC_INFO = unsafe { zeroed() };
            info.FileAttributes = FILE_ATTRIBUTE_NORMAL;
            let _ =
                open(path, FILE_WRITE_ATTRIBUTES).and_then(|file| set(&file, FileBasicInfo, &info));
        } else if tries < 10 {
            // An antivirus may look at it right now.
            std::thread::sleep(Duration::from_millis(100));
        } else {
            return Err(error).with_context(|| format!("delete {}", path.display()));
        }
    }
}
