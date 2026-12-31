//! The btrfs driver: which one runs.

use std::{
    fs,
    path::{Path, PathBuf},
    ptr::null_mut,
};

use anyhow::{Context, Result, ensure};
use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;

pub const FOLDER: &str = r"C:\Windows\System32\drivers";
/// Windows forgets this key at a restart, but not when it hibernates. tools/driver-update/update.ps1 uses it too. While it is
/// there, the driver that starts next has never started, and can't be the way back.
const WAITS: &str = r"SOFTWARE\btrfs-driver-update";

/// The file of the driver that Windows has in memory. The registry only says which one starts next time.
pub fn running() -> Result<PathBuf> {
    // SystemModuleInformationEx: a list with the size of each part first, the path at 48 and the checksum at 304.
    let mut data = vec![0u8; 4 << 20];
    let status = unsafe {
        NtQuerySystemInformation(77, data.as_mut_ptr().cast(), data.len() as u32, null_mut())
    };
    ensure!(status >= 0, "Windows gave no list of its drivers");
    let mut at = 0;
    loop {
        let part = data.get(at..at + 312).context("read the list of drivers")?;
        let path = part[48..304].split(|b| *b == 0).next().unwrap_or_default();
        let path = String::from_utf8_lossy(path);
        let name = path.rsplit('\\').next().unwrap_or_default();
        if name.to_lowercase().starts_with("btrfs") {
            let file = Path::new(FOLDER).join(name);
            let loaded = u32::from_le_bytes(part[304..308].try_into()?);
            ensure!(
                checksum(&fs::read(&file)?) == Some(loaded),
                "{} changed after Windows started. Restart first",
                file.display()
            );
            return Ok(file);
        }
        let next = usize::from(u16::from_le_bytes(part[..2].try_into()?));
        ensure!(next != 0, "no btrfs driver runs");
        at += next;
    }
}

/// The one that is in the header of a program.
fn checksum(file: &[u8]) -> Option<u32> {
    let number = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    number(number(60)? as usize + 88)
}
