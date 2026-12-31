//! Files and folders, each held by its handle. A normal user can put a link in the place of one of their folders at any
//! moment, also in a snapshot. So no path of more than one part is opened here, and no link is followed.

use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io,
    mem::{size_of, zeroed},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::Path,
    ptr::{null, null_mut},
};

use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_FOR_BACKUP_INTENT,
            FILE_OPEN_IF, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
        },
    },
    Win32::{
        Foundation::{
            ERROR_NO_MORE_FILES, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING,
        },
        Storage::FileSystem::*,
        System::IO::IO_STATUS_BLOCK,
    },
};
use wob_disk::windows::fs_control;

use crate::rights::{self, Descriptor, ONLY_ADMINISTRATORS_WRITE, Rights};

const GET_FILE_IDS: u32 = 0x0022_20a6;
const GET_UUID: u32 = 0x0022_20e2;
const FIRST_FILE: u64 = 0x100;
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

/// Which file it is, and the number of its snapshot.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ids {
    pub snapshot: u64,
    pub file: u64,
}

/// The driver shows an empty folder with these numbers in the place of a snapshot inside a snapshot.
const STAND_IN: Ids = Ids {
    snapshot: 1,
    file: 2,
};

/// What a folder says about one of the things in it. That can be old already.
pub struct Entry {
    pub name: Vec<u16>,
    pub ids: Ids,
    attributes: u32,
}

impl Entry {
    /// A link to a folder is a folder itself, and can hold files that no path leads to.
    pub fn can_hold_files(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_DIRECTORY != 0
    }

    pub fn is_snapshot(&self) -> bool {
        self.ids.file == FIRST_FILE
    }

    /// The rights to delete it, and to look in it when it is a folder.
    pub fn delete_access(&self) -> u32 {
        // Not always: the stand-in for a snapshot refuses the right to change it.
        let change = if self.attributes & FILE_ATTRIBUTE_READONLY != 0 {
            FILE_WRITE_ATTRIBUTES
        } else {
            0
        };
        let look = if self.can_hold_files() {
            FILE_LIST_DIRECTORY
        } else {
            0
        };
        DELETE | change | look
    }
}

pub struct Node {
    file: File,
    pub ids: Ids,
    pub attributes: u32,
}

impl Node {
    /// Someone can change a folder on the way there, so check `ids` after it.
    pub fn open(path: &Path, access: u32) -> io::Result<Self> {
        let file = OpenOptions::new()
            .access_mode(access | FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        Self::new(file)
    }

    fn new(file: File) -> io::Result<Self> {
        // The snapshot, the file, and whether it is the top of the disk.
        let mut ids = [0u64; 3];
        let output = unsafe { std::slice::from_raw_parts_mut(ids.as_mut_ptr().cast(), 24) };
        dos(fs_control(&file, GET_FILE_IDS, &[], output).0)?;
        let mut info: FILE_BASIC_INFO = unsafe { zeroed() };
        ask(
            &file,
            FileBasicInfo,
            (&raw mut info).cast(),
            size_of_val(&info),
        )?;
        Ok(Self {
            file,
            ids: Ids {
                snapshot: ids[0],
                file: ids[1],
            },
            attributes: info.FileAttributes,
        })
    }

    fn at(
        &self,
        name: &[u16],
        access: u32,
        how: u32,
        options: u32,
        rights: Option<&Descriptor>,
    ) -> io::Result<Self> {
        let size = size_of_val(name) as u16;
        let name = UNICODE_STRING {
            Length: size,
            MaximumLength: size,
            Buffer: name.as_ptr().cast_mut(),
        };
        let place = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: self.file.as_raw_handle(),
            ObjectName: &name,
            Attributes: OBJ_CASE_INSENSITIVE,
            SecurityDescriptor: rights.map_or(null(), |r| r.0.cast_const().cast()),
            SecurityQualityOfService: null(),
        };
        let mut handle = null_mut();
        let mut status: IO_STATUS_BLOCK = unsafe { zeroed() };
        dos(unsafe {
            NtCreateFile(
                &mut handle,
                access | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                &place,
                &mut status,
                null(),
                FILE_ATTRIBUTE_NORMAL,
                SHARE_ALL,
                how,
                options
                    | FILE_OPEN_REPARSE_POINT
                    | FILE_OPEN_FOR_BACKUP_INTENT
                    | FILE_SYNCHRONOUS_IO_NONALERT,
                null(),
                0,
            )
        })?;
        Self::new(unsafe { File::from_raw_handle(handle) })
    }

    /// One thing in this folder. A link comes back as the link itself.
    pub fn child(&self, name: &[u16], access: u32) -> io::Result<Self> {
        self.at(name, access, FILE_OPEN, 0, None)
    }

    /// Makes an empty file in this folder, or opens the one that is there.
    pub fn new_file(&self, name: &str, access: u32) -> io::Result<Self> {
        let name: Vec<u16> = name.encode_utf16().collect();
        self.at(&name, access, FILE_OPEN_IF, FILE_NON_DIRECTORY_FILE, None)
    }

    /// Makes a folder that only an administrator can change, or repairs the one that is there.
    pub fn our_folder(&self, name: &str, access: u32) -> io::Result<Self> {
        let name: Vec<u16> = name.encode_utf16().collect();
        let rights = Descriptor::new(ONLY_ADMINISTRATORS_WRITE)?;
        let access = access | READ_CONTROL | WRITE_DAC | WRITE_OWNER;
        let folder = self.at(
            &name,
            access,
            FILE_OPEN_IF,
            FILE_DIRECTORY_FILE,
            Some(&rights),
        )?;
        if !folder.is_folder() || folder.ids.snapshot != self.ids.snapshot {
            return Err(io::Error::other(
                "a link or a subvolume is in its place. Delete that first",
            ));
        }
        if folder.rights()?.others_can_change() {
            rights::set(&folder.file, &rights)?;
        }
        Ok(folder)
    }

    /// Needs READ_CONTROL.
    pub fn rights(&self) -> io::Result<Rights> {
        rights::read(&self.file)
    }

    pub fn file(&self) -> &File {
        &self.file
    }

    /// Something deeper in this snapshot, or nothing when a link or another snapshot is on the way.
    pub fn find(&self, parts: &[&str], access: u32) -> io::Result<Option<Self>> {
        let mut folder: Option<Self> = None;
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            let name: Vec<u16> = part.encode_utf16().collect();
            let next = match folder
                .as_ref()
                .unwrap_or(self)
                .child(&name, if last { access } else { 0 })
            {
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                other => other?,
            };
            let right = if last {
                next.is_file()
            } else {
                next.is_folder()
            };
            if !right || next.ids.snapshot != self.ids.snapshot {
                return Ok(None);
            }
            folder = Some(next);
        }
        Ok(folder)
    }

    /// The number of the snapshot that this is the top of.
    /// The id of its btrfs disk. The boot loader's note has it too, but that is gone when Windows wakes after hibernation.
    pub fn disk(&self) -> io::Result<[u8; 16]> {
        let mut id = [0; 16];
        dos(fs_control(&self.file, GET_UUID, &[], &mut id).0)?;
        Ok(id)
    }

    pub fn snapshot(&self) -> Option<u64> {
        (self.ids.file == FIRST_FILE).then_some(self.ids.snapshot)
    }

    pub fn is_folder(&self) -> bool {
        is_folder(self.attributes) && self.ids != STAND_IN
    }

    pub fn can_hold_files(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_DIRECTORY != 0 && self.ids != STAND_IN
    }

    pub fn is_link(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }

    fn is_file(&self) -> bool {
        self.attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == 0
    }

    /// It can be deleted along with the snapshot of this number.
    pub fn belongs_to(&self, snapshot: u64) -> bool {
        self.ids.snapshot == snapshot || self.ids == STAND_IN
    }

    pub fn is_read_only(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_READONLY != 0
    }

    pub fn entries(&self) -> io::Result<Vec<Entry>> {
        let mut all = vec![];
        let mut buffer = vec![0u64; 8192];
        let mut class = FileIdBothDirectoryRestartInfo;
        loop {
            let size = size_of_val(&buffer[..]);
            match ask(&self.file, class, buffer.as_mut_ptr().cast(), size) {
                Err(e) if e.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) => return Ok(all),
                other => other?,
            }
            class = FileIdBothDirectoryInfo;
            let mut at = buffer.as_ptr().cast::<u8>();
            loop {
                let info = at.cast::<FILE_ID_BOTH_DIR_INFO>();
                let (next, name) = unsafe {
                    let name = (&raw const (*info).FileName).cast::<u16>();
                    let length = (*info).FileNameLength as usize / 2;
                    (
                        (*info).NextEntryOffset,
                        std::slice::from_raw_parts(name, length),
                    )
                };
                if name != [u16::from(b'.')] && name != [u16::from(b'.'); 2] {
                    let (attributes, id) =
                        unsafe { ((*info).FileAttributes, (*info).FileId as u64) };
                    all.push(Entry {
                        name: name.to_vec(),
                        ids: Ids {
                            snapshot: id >> 40,
                            file: id & 0xff_ffff_ffff,
                        },
                        attributes,
                    });
                }
                if next == 0 {
                    break;
                }
                at = unsafe { at.add(next as usize) };
            }
        }
    }

    /// The driver only gives rights to change a read-only snapshot when it is opened after this.
    pub fn set_read_only(&self, on: bool) -> io::Result<()> {
        let others = self.attributes & !FILE_ATTRIBUTE_READONLY;
        let this = if on {
            FILE_ATTRIBUTE_READONLY
        } else {
            FILE_ATTRIBUTE_NORMAL
        };
        let mut info: FILE_BASIC_INFO = unsafe { zeroed() };
        info.FileAttributes = others | this;
        self.set(FileBasicInfo, &info)
    }

    /// Deletes exactly this file, link or empty folder, whatever its name leads to by now.
    pub fn delete(&self) -> io::Result<()> {
        if self.is_read_only() {
            // Windows refuses to delete a read-only file.
            self.set_read_only(false)?;
        }
        let info = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
        };
        self.set(FileDispositionInfoEx, &info)
    }

    fn set<T>(&self, class: i32, info: &T) -> io::Result<()> {
        let (info, size) = ((&raw const *info).cast(), size_of::<T>() as u32);
        done(unsafe { SetFileInformationByHandle(self.file.as_raw_handle(), class, info, size) })
    }
}

fn is_folder(attributes: u32) -> bool {
    attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
        == FILE_ATTRIBUTE_DIRECTORY
}

fn ask(file: &File, class: i32, to: *mut c_void, size: usize) -> io::Result<()> {
    done(unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), class, to, size as u32) })
}

fn done(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn dos(status: i32) -> io::Result<()> {
    if status >= 0 {
        return Ok(());
    }
    let code = unsafe { RtlNtStatusToDosError(status) };
    Err(io::Error::from_raw_os_error(code as i32))
}
