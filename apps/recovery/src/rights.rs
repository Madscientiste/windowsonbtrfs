//! Who owns a file or folder, and who may change it. The first half is pure code, tested on Linux.

/// One line in the rights of a file: this account may do this.
pub struct Allow {
    pub who: String,
    pub mask: u32,
}

pub struct Rights {
    pub owner: String,
    pub allow: Vec<Allow>,
}

/// The system, the administrators, and the part of Windows that installs updates.
const TRUSTED: &[&str] = &[
    "S-1-5-18",
    "S-1-5-32-544",
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
];

/// Write, append, write attributes (both kinds), delete children, delete, change rights, take ownership, all, write.
const CHANGE: u32 =
    0x2 | 0x4 | 0x10 | 0x100 | 0x40 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;

pub fn is_trusted(who: &str) -> bool {
    TRUSTED.contains(&who)
}

impl Rights {
    /// Someone without the rights of an administrator can change it. An owner can always change the rights.
    pub fn others_can_change(&self) -> bool {
        let open = |a: &Allow| a.mask & CHANGE != 0 && !is_trusted(&a.who);
        !is_trusted(&self.owner) || self.allow.iter().any(open)
    }
}

#[cfg(windows)]
pub use real::{Descriptor, ONLY_ADMINISTRATORS, ONLY_ADMINISTRATORS_WRITE, read, set};

#[cfg(windows)]
mod real {
    use std::{
        fs::File,
        io,
        os::windows::io::AsRawHandle,
        ptr::{addr_of, null_mut},
    };

    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{Authorization::*, *},
    };
    use wob_disk::windows::wide;

    use super::{Allow, Rights};

    /// Everyone may still read an old file of a snapshot, when they could read it in the Windows of that day. New
    /// folders in it get the same rights. A snapshot keeps the rights that C:\ has.
    pub const ONLY_ADMINISTRATORS_WRITE: &str =
        "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1200a9;;;BU)";

    pub const ONLY_ADMINISTRATORS: &str = "O:BAD:P(A;;FA;;;BA)(A;;FA;;;SY)";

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

    /// Only for the file or folder itself. The tools of Windows would go through all snapshots in it.
    pub fn set(file: &File, rights: &Descriptor) -> io::Result<()> {
        let parts = OWNER_SECURITY_INFORMATION
            | DACL_SECURITY_INFORMATION
            | PROTECTED_DACL_SECURITY_INFORMATION;
        done(unsafe { SetKernelObjectSecurity(file.as_raw_handle(), parts, rights.0) })
    }

    pub fn read(file: &File) -> io::Result<Rights> {
        let (mut owner, mut list, mut all) = (null_mut(), null_mut(), null_mut());
        let error = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut list,
                null_mut(),
                &mut all,
            )
        };
        if error != 0 {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        let _all = Descriptor(all);
        let mut allow = vec![];
        if list.is_null() {
            // No list at all means that everyone may do everything.
            allow.push(Allow {
                who: "everyone".into(),
                mask: u32::MAX,
            });
        } else {
            for index in 0..u32::from(unsafe { (*list).AceCount }) {
                let mut at = null_mut();
                done(unsafe { GetAce(list, index, &mut at) })?;
                let ace = at.cast::<ACCESS_ALLOWED_ACE>();
                let (header, mask) = unsafe { ((*ace).Header, (*ace).Mask) };
                // 1, 6, 10 and 12 take rights away. The flag says that a line is only for what gets made in there.
                if matches!(header.AceType, 1 | 6 | 10 | 12)
                    || u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0
                {
                    continue;
                }
                let who = if header.AceType == 0 {
                    name(unsafe { addr_of!((*ace).SidStart) }.cast_mut().cast())?
                } else {
                    "a line with a condition".into()
                };
                allow.push(Allow { who, mask });
            }
        }
        Ok(Rights {
            owner: name(owner)?,
            allow,
        })
    }

    fn name(sid: PSID) -> io::Result<String> {
        let mut text = null_mut();
        done(unsafe { ConvertSidToStringSidW(sid, &mut text) })?;
        let length = (0..).take_while(|i| unsafe { *text.add(*i) } != 0).count();
        let name = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
        unsafe { LocalFree(text.cast()) };
        Ok(name)
    }

    fn done(ok: i32) -> io::Result<()> {
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADMINISTRATORS: &str = "S-1-5-32-544";
    const USERS: &str = "S-1-5-32-545";
    const BOB: &str = "S-1-5-21-1-2-3-1001";

    fn open(owner: &str, who: &str, mask: u32) -> bool {
        let allow = [(ADMINISTRATORS, 0x1f_01ff), (who, mask)];
        let allow = allow.map(|(who, mask)| Allow {
            who: who.into(),
            mask,
        });
        Rights {
            owner: owner.into(),
            allow: allow.into(),
        }
        .others_can_change()
    }

    #[test]
    fn only_reading_is_no_change() {
        assert!(!open(ADMINISTRATORS, USERS, 0x12_00a9));
        assert!(!open(ADMINISTRATORS, "S-1-5-18", 0x1f_01ff));
        // What Windows gives on a new folder in C:\: make files, make folders.
        assert!(open(ADMINISTRATORS, USERS, 0x2));
        assert!(open(ADMINISTRATORS, USERS, 0x4));
        assert!(open(ADMINISTRATORS, USERS, 0x4000_0000));
        assert!(open(BOB, USERS, 0x12_00a9));
    }
}
