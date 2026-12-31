//! Asks the boot loader for one snapshot at the next start, and restarts the PC.

use std::{
    ptr::null,
    thread::sleep,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::{
    Foundation::{ERROR_ENVVAR_NOT_FOUND, GetLastError},
    System::{
        Shutdown::{
            EWX_REBOOT, ExitWindowsEx, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
        },
        WindowsProgramming::{GetFirmwareEnvironmentVariableW, SetFirmwareEnvironmentVariableExW},
    },
};
use wob_disk::windows::{enable_privilege, wide};

use crate::{
    once::{self, Loader},
    windows::registry_has,
};

const OURS: &str = "{6d0a7f15-2b43-4c9e-8f61-0e57b294d83c}";
const CHOICE: &str = "WindowsOnBtrfsStartOnce";
/// Kept without power, and there for the loader and for Windows.
const LASTING: u32 = 7;

/// One of our variables in the firmware, or nothing when it isn't there.
pub fn variable(name: &str) -> Result<Option<Vec<u8>>> {
    let mut data = [0u8; 256];
    let size = unsafe {
        GetFirmwareEnvironmentVariableW(
            wide(name).as_ptr(),
            wide(OURS).as_ptr(),
            data.as_mut_ptr().cast(),
            data.len() as u32,
        )
    };
    let error = unsafe { GetLastError() };
    match size {
        0 if error == ERROR_ENVVAR_NOT_FOUND => Ok(None),
        0 => bail!("the firmware did not answer (error {error})"),
        _ => Ok(Some(data[..size as usize].to_vec())),
    }
}

fn set_choice(data: &[u8]) -> bool {
    unsafe {
        SetFirmwareEnvironmentVariableExW(
            wide(CHOICE).as_ptr(),
            wide(OURS).as_ptr(),
            if data.is_empty() {
                null()
            } else {
                data.as_ptr().cast()
            },
            data.len() as u32,
            LASTING,
        ) != 0
    }
}

/// The boot loader that started this Windows, when it says so.
pub fn loader() -> Option<Loader> {
    Loader::read(&variable("WindowsOnBtrfsLoader").ok()??)
}

/// Whether a choice waits for the next start.
pub fn is_chosen() -> bool {
    !matches!(variable(CHOICE), Ok(None))
}

pub fn forget() -> Result<()> {
    set_choice(&[]);
    ensure!(
        !is_chosen(),
        "the PC may still start the snapshot at the next restart. Press a key when its name is on the screen"
    );
    Ok(())
}

/// Something that Windows finishes at the next restart, such as an update.
pub fn waits_for_restart() -> bool {
    const VERSION: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion";
    registry_has(
        &format!(r"{VERSION}\Component Based Servicing\RebootPending"),
        None,
    ) || registry_has(
        &format!(r"{VERSION}\WindowsUpdate\Auto Update\RebootRequired"),
        None,
    ) || registry_has(
        r"SYSTEM\CurrentControlSet\Control\Session Manager",
        Some("PendingFileRenameOperations"),
    )
}

/// Leaves the choice, and asks for a normal restart. Programs with unsaved work can stop it, and so can the user. This
/// only comes back when the PC did not restart in time.
pub fn start(snapshot: u64, limit: Duration) -> Result<()> {
    enable_privilege("SeShutdownPrivilege", "get the right to restart the PC")?;
    let disk = variable("WindowsOnBtrfsVolume")?
        .filter(|note| note.len() == 24)
        .and_then(|note| note[..16].try_into().ok())
        .context("the boot loader did not say which disk it started from")?;
    let choice = once::choice(&disk, snapshot);
    if !set_choice(&choice) || variable(CHOICE)?.as_deref() != Some(&choice[..]) {
        forget()?;
        bail!("the firmware did not keep the choice for the next start");
    }
    // A restart never saves Windows for a fast start, and without "force" no program loses its work.
    let reason = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
    if unsafe { ExitWindowsEx(EWX_REBOOT, reason) } == 0 {
        let error = unsafe { GetLastError() };
        forget()?;
        bail!("Windows refused to restart (error {error})");
    }
    let start = Instant::now();
    while start.elapsed() < limit {
        sleep(Duration::from_millis(500));
    }
    forget()?;
    bail!(
        "the PC did not restart, so the next start is a normal one. Close your programs, and try again"
    )
}
