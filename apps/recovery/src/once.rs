//! The choice of one snapshot for the next start only, as the boot loader reads it, and what the loader says about
//! itself. Pure code, tested on Linux. Its other half is system/bootloader/src/start/once.h.

use crate::rules::{Kind, Snapshot};

/// `once_choice`: the version, zeros, the ID of the disk, and the number of the snapshot.
pub fn choice(disk: &[u8; 16], snapshot: u64) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[0] = 1;
    bytes[8..24].copy_from_slice(disk);
    bytes[24..].copy_from_slice(&snapshot.to_le_bytes());
    bytes
}

/// The boot loader that started this Windows. An older one leaves no mark.
#[derive(Debug, PartialEq, Eq)]
pub struct Loader {
    /// Its commit and the date.
    pub build: String,
    /// One bit for each thing that a boot loader learned after the first ones.
    pub can: u32,
}

/// It starts a snapshot once, without a choice in its menu.
pub const START_ONCE: u32 = 1;

impl Loader {
    /// `loader_mark`: the version, what it can do, and the text of its build.
    pub fn read(mark: &[u8]) -> Option<Self> {
        let number = |at: usize| Some(u32::from_le_bytes(mark.get(at..at + 4)?.try_into().ok()?));
        let build = mark.get(8..64)?.split(|b| *b == 0).next()?;
        let good = mark.len() == 64
            && number(0)? == 1
            && build.iter().all(|b| b.is_ascii_graphic() || *b == b' ');
        let can = number(4)?;
        good.then(|| Self {
            build: String::from_utf8_lossy(build).into_owned(),
            can,
        })
    }
}

/// Why this one can't start, or nothing when it can. The boot menu would not show it either.
pub fn refusal(snapshot: &Snapshot) -> Option<&'static str> {
    if snapshot.running {
        Some("It is the Windows that runs now")
    } else if snapshot.kind == Kind::HalfDeleted {
        Some("It is half deleted")
    } else if !snapshot.ours {
        Some("Another user made it")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Found;

    #[test]
    fn writes_what_the_loader_reads() {
        let bytes = choice(&[7; 16], 0x1234);
        assert_eq!(bytes[..8], [1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(bytes[8..24], [7; 16]);
        assert_eq!(bytes[24..], [0x34, 0x12, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn knows_the_loader_by_its_mark() {
        let mut mark = [0; 64];
        mark[0] = 1;
        mark[4] = 1;
        mark[8..26].copy_from_slice(b"1234567 2026-12-31");
        let loader = Loader::read(&mark).unwrap();
        assert!(loader.can & START_ONCE != 0 && loader.build == "1234567 2026-12-31");
        mark[4] = 2;
        assert_eq!(Loader::read(&mark).unwrap().can, 2);
        assert_eq!(Loader::read(&mark[..63]), None);
        assert_eq!(Loader::read(&[]), None);
        mark[9] = b'\n';
        assert_eq!(Loader::read(&mark), None);
        mark[9] = b'2';
        mark[0] = 2;
        assert_eq!(Loader::read(&mark), None);
    }

    #[test]
    fn refuses_what_the_boot_menu_does_not_show() {
        let made = |change: fn(&mut Found), running| {
            let mut found = Found {
                id: 300,
                name: "2026-12-30 18.05".into(),
                path: "top/Snapshots/2026-12-30 18.05".into(),
                read_only: true,
                in_daily: false,
                ours: true,
                half_deleted: false,
            };
            change(&mut found);
            refusal(&Snapshot::new(found, running))
        };
        assert_eq!(made(|_| {}, 5), None);
        assert!(made(|_| {}, 300).is_some());
        assert!(made(|f| f.half_deleted = true, 5).is_some());
        assert!(made(|f| f.ours = false, 5).is_some());
    }
}
