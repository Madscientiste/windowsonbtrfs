//! Who may do what with a folder.

use std::{io, path::Path, ptr::null_mut};

use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::CreateDirectoryW,
};

use crate::windows::wide;

/// Everyone may still read an old file of a snapshot, when they could read it in the Windows of that day. New
/// folders in it get the same rights. A snapshot keeps the rights that C:\ has.
pub const ONLY_ADMINISTRATORS_WRITE: &str =
    "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1200a9;;;BU)";

/// Rights as Windows wants them.
pub struct Descriptor(pub PSECURITY_DESCRIPTOR);

impl Descriptor {
    pub fn new(text: &str) -> io::Result<Self> {
        let mut made = null_mut();
        let text = wide(text);
        done(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut made,
                null_mut(),
            )
        })?;
        Ok(Self(made))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

/// Makes a new folder that has these rights from its first moment.
pub fn make_folder(path: &Path, rights: &Descriptor) -> io::Result<()> {
    let rights = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rights.0,
        bInheritHandle: 0,
    };
    done(unsafe { CreateDirectoryW(wide(&path.display().to_string()).as_ptr(), &rights) })
}

fn done(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
