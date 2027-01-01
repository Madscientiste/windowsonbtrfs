//! The two ways to a running VM: its serial port, which only talks, and the socket of QEMU.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::Result;

use crate::project::Project;

/// What QEMU wrote from the serial port. The file does not exist at first.
pub struct Port {
    path: PathBuf,
    at: u64,
    rest: Vec<u8>,
}

impl Port {
    pub fn of(vm: &Path) -> Self {
        Self {
            path: vm.join("serial.log"),
            at: 0,
            rest: Vec::new(),
        }
    }

    pub fn lines(&mut self) -> Result<Vec<String>> {
        if let Ok(mut file) = File::open(&self.path) {
            file.seek(SeekFrom::Start(self.at))?;
            self.at += file.read_to_end(&mut self.rest)? as u64;
        }
        let whole = self.rest.iter().rposition(|byte| *byte == b'\n');
        let lines = self.rest.drain(..whole.map_or(0, |last| last + 1));
        let lines = String::from_utf8_lossy(&lines.collect::<Vec<_>>()).into_owned();
        Ok(lines.lines().map(Into::into).collect())
    }
}

/// Keeps what the screen of the VM shows. Returns whether that worked.
pub fn picture(project: &Project, vm: &Path, file: &Path) -> bool {
    let shot = Command::new(project.root.join("tools/lab/qmp.py"))
        .arg(vm.join("qmp.sock"))
        .arg("screenshot")
        .arg(file)
        .output();
    shot.is_ok_and(|shot| shot.status.success()) && file.is_file()
}

/// Stops the VM at once, as when the power goes. Returns what the lab's script said.
pub fn cut_power(project: &Project, vm: &Path) -> Result<String> {
    let quit = Command::new(project.root.join("tools/lab/qmp.py"))
        .arg(vm.join("qmp.sock"))
        .arg("quit")
        .output()?;
    Ok(String::from_utf8_lossy(&quit.stdout).trim().to_owned())
}
