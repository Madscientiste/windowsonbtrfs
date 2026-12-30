//! Reads the logs of the Windows that runs now.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::null_mut,
};

use anyhow::{Context, Result};
use windows_sys::{
    Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
    core::w,
};

use crate::gather::Gathered;

/// Windows keeps its logs open, so its own tool first copies them to a temporary folder. The folder is deleted at the end.
pub fn read(boot_log: Option<&Path>) -> Result<Gathered> {
    let mut all = Gathered::default();
    let windows =
        PathBuf::from(std::env::var_os("SystemRoot").context("Windows does not say where it is")?);
    all.learn_people(&windows);
    for name in ["USERNAME", "COMPUTERNAME", "USERDOMAIN"] {
        all.private.add(&std::env::var(name).unwrap_or_default());
    }
    let folder = tempfile::tempdir().context("can't make a temporary folder")?;
    for log in ["System", "Setup"] {
        let status = Command::new(windows.join("System32/wevtutil.exe"))
            .args(["export-log", log])
            .arg(folder.path().join(format!("{log}.evtx")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !status.is_ok_and(|s| s.success()) {
            all.missing.push(format!(
                "Windows did not give us its log {log}. Try again as administrator."
            ));
        }
    }
    let result = all.read(Some(folder.path()), boot_log, true);
    let kept = folder.path().to_owned();
    // Also after an error. Only a program that holds a copy open, such as a virus scanner, can stop this.
    if let Err(error) = folder.close() {
        eprintln!(
            "Please delete the copies of the logs yourself, in {}: {error}",
            kept.display()
        );
    }
    result
}

/// The partition that this Windows was started from. It has no letter, so it is named by its device.
pub fn boot_partition() -> Option<PathBuf> {
    let mut text = [0u16; 260];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: Windows writes at most `size` bytes to `text`.
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\Setup"),
            w!("SystemPartition"),
            RRF_RT_REG_SZ,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let end = text.iter().position(|c| *c == 0)?;
    let device = String::from_utf16_lossy(&text[..end]);
    (error == 0 && device.starts_with("\\Device\\"))
        .then(|| format!("\\\\?\\GLOBALROOT{device}\\").into())
}
