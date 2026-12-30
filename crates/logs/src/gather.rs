//! Finds the logs and reads them. It never writes and never mounts a disk.

use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use anyhow::{Result, bail};

use crate::{
    boot_log::{self, BootLog},
    event,
    privacy::Private,
    starts::{self, End, Start},
};

/// The log of our loader has 128 KB. A much larger file is something else.
const BOOT_LOG_SIZE: u64 = 256 * 1024;
const LOGS: [&str; 4] = ["Windows", "System32", "winevt", "Logs"];

/// All that we could read of one computer.
#[derive(Debug, Default)]
pub struct Gathered {
    pub starts: Vec<Start>,
    pub private: Private,
    /// What we could not read, in words for the reader.
    pub missing: Vec<String>,
}

/// `windows` is a drive with Windows on it, or its Windows folder. `boot_log` is a file, or nothing to look for it.
pub fn from_folder(windows: Option<&Path>, boot_log: Option<&Path>) -> Result<Gathered> {
    let mut all = Gathered::default();
    let logs = windows.map(|path| {
        // A path to the Windows folder itself works too.
        inside(path, &LOGS).or_else(|| inside(path, &LOGS[1..]))
    });
    match logs {
        Some(Some(logs)) => {
            all.learn_people(windows.unwrap_or(Path::new("/")));
            return all.read(Some(&logs), boot_log, false);
        }
        Some(None) => bail!(
            "There is no Windows in this folder. Give the drive, or its folder named Windows."
        ),
        None => all.missing.push(
            "We found no Windows, so its events are not here. Name its folder with --windows."
                .into(),
        ),
    }
    all.read(None, boot_log, false)
}

impl Gathered {
    pub(crate) fn read(
        mut self,
        logs: Option<&Path>,
        boot_log: Option<&Path>,
        running: bool,
    ) -> Result<Self> {
        let loader = self.boot_log(boot_log)?;
        let mut events = |name| logs.map(|logs| self.events(logs, name)).unwrap_or_default();
        let (system, setup) = (events("System.evtx"), events("Setup.evtx"));
        if system.is_empty() && loader.starts.is_empty() {
            bail!(
                "We found no log that we can read.\n{}",
                self.missing.join("\n")
            );
        }
        self.private.learn(&system);
        let newest_damaged = loader.newest_damaged;
        self.starts = starts::put_together(loader, system, running);
        // A Windows that runs now is the newest start itself.
        if newest_damaged && !running {
            self.starts.push(Start {
                end: End::Damaged,
                ..Start::default()
            });
        }
        starts::add_events(&mut self.starts, setup);
        Ok(self)
    }

    fn events(&mut self, logs: &Path, name: &str) -> Vec<event::Event> {
        let Some(path) = inside(logs, &[name]) else {
            self.missing.push(format!("{name} is not there."));
            return vec![];
        };
        match event::read(&path) {
            Ok(log) => {
                log.computers
                    .iter()
                    .for_each(|computer| self.private.add(computer));
                if log.damaged > 0 {
                    self.missing.push(format!(
                        "{name} is damaged in {}, so some events are not here.",
                        places(log.damaged)
                    ));
                }
                log.events
            }
            Err(error) => {
                self.missing
                    .push(format!("We could not read {name}: {}.", reason(&error)));
                vec![]
            }
        }
    }

    fn boot_log(&mut self, given: Option<&Path>) -> Result<BootLog> {
        let paths = given.map_or_else(
            || {
                boot_partitions()
                    .iter()
                    .flat_map(|p| boot_logs(p))
                    .collect()
            },
            |p| vec![p.into()],
        );
        let mut newest: Option<BootLog> = None;
        for path in paths {
            match read_start(&path) {
                Ok(bytes) => {
                    let log = boot_log::parse(&bytes);
                    let time = |log: &BootLog| log.starts.last().and_then(|s| s.time);
                    if newest.as_ref().is_none_or(|n| time(n) < time(&log)) {
                        newest = Some(log);
                    }
                }
                Err(error) if given.is_some() => {
                    bail!("We could not read the log of our boot loader: {error}.")
                }
                Err(error) => self.missing.push(format!(
                    "We could not read the log of our boot loader: {}.",
                    reason(&error.into())
                )),
            }
        }
        let Some(log) = newest else {
            let help = if cfg!(windows) {
                "Only an administrator can read it."
            } else {
                "Mount the boot partition, or name the file with --boot-log."
            };
            self.missing
                .push(format!("We found no log of our boot loader. {help}"));
            return Ok(BootLog::default());
        };
        if log.damaged > 0 {
            self.missing.push(format!(
                "The log of our boot loader is damaged in {}.",
                places(log.damaged)
            ));
        }
        Ok(log)
    }

    /// The folders of the users have their names.
    pub(crate) fn learn_people(&mut self, windows: &Path) {
        let users = [
            inside(windows, &["Users"]),
            windows.parent().and_then(|drive| inside(drive, &["Users"])),
        ];
        for user in users
            .into_iter()
            .flatten()
            .flat_map(fs::read_dir)
            .flatten()
            .flatten()
        {
            self.private.add(&user.file_name().to_string_lossy());
        }
    }
}

pub(crate) fn read_start(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = fs::File::open(path)?;
    file.take(BOOT_LOG_SIZE).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn places(count: usize) -> String {
    if count == 1 {
        "1 place".into()
    } else {
        format!("{count} places")
    }
}

/// Without the path, because it can hold a name.
fn reason(error: &anyhow::Error) -> String {
    match error
        .root_cause()
        .downcast_ref::<io::Error>()
        .map(io::Error::kind)
    {
        Some(io::ErrorKind::PermissionDenied) if cfg!(windows) => {
            "only an administrator may read it".into()
        }
        Some(io::ErrorKind::PermissionDenied) => {
            "only root may read it, so try again with sudo".into()
        }
        Some(kind) => kind.to_string(),
        None => "it is damaged".into(),
    }
}

/// Follows the names from a folder, whatever their case: Linux sees a difference, and Windows does not.
fn inside(folder: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().try_fold(folder.to_owned(), |folder, name| {
        let exact = folder.join(name);
        if exact.exists() {
            return Some(exact);
        }
        let entries = fs::read_dir(&folder).ok()?.flatten();
        entries
            .map(|e| e.path())
            .find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)))
    })
}

/// The loader keeps its log in its own folder under EFI, such as EFI/WindowsOnBtrfs or EFI/Microsoft/Boot.
fn boot_logs(partition: &Path) -> Vec<PathBuf> {
    let folders = |of: PathBuf| {
        fs::read_dir(of)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
    };
    let first: Vec<_> = inside(partition, &["EFI"])
        .into_iter()
        .flat_map(folders)
        .collect();
    let second: Vec<_> = first.iter().cloned().flat_map(folders).collect();
    first
        .iter()
        .chain(&second)
        .filter_map(|folder| inside(folder, &["boot.log"]))
        .collect()
}

#[cfg(not(windows))]
fn boot_partitions() -> Vec<PathBuf> {
    let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    mounts.lines().filter_map(vfat_folder).collect()
}

/// From "/dev/nvme0n1p1 /boot/efi vfat rw 0 0". Linux writes a space in a path as "\040".
#[cfg(not(windows))]
fn vfat_folder(line: &str) -> Option<PathBuf> {
    let mut fields = line.split(' ').skip(1);
    let (folder, kind) = (fields.next()?, fields.next()?);
    (kind == "vfat").then(|| folder.replace("\\040", " ").into())
}

#[cfg(windows)]
fn boot_partitions() -> Vec<PathBuf> {
    crate::live::boot_partition().into_iter().collect()
}
