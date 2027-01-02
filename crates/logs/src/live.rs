//! Reads the logs of the Windows that runs now.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result};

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

/// The partition with our boot loader.
pub fn boot_partition() -> Option<PathBuf> {
    Some((wob_disk::windows::boot_partition().ok()? + "\\").into())
}
