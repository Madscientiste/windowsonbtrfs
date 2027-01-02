//! The steps. Each of them can run again, so a run that stopped halfway is repaired by the next one.

use std::{
    fs, io,
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use windows::Win32::UI::Shell::{FOLDERID_CommonPrograms, FOLDERID_ProgramFiles};

use crate::windows::{self as system, ENTRY};

/// Empty in the copy that stays on the PC. That one only registers and removes.
const FILES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/files.rs"));
const VERSION: Option<&str> = option_env!("WOB_VERSION");
const NAME: &str = "WoB Manager";
const MANAGER: &str = "wob-manager.exe";
const SNAPSHOTS: &str = "wob-snapshot.exe";
/// The copy of this program that stays.
const SETUP: &str = "wob-setup.exe";

/// The programs that can run for a while, and what the person reads then.
const RUNS: [(&str, &str); 5] = [
    (MANAGER, "WoB Manager is open. Close it, then try again."),
    (
        SNAPSHOTS,
        "A snapshot is being made or deleted. Wait until that is done, then try again.",
    ),
    (
        "wob-resize.exe",
        "A drive is getting another size. Wait until that is done, then try again.",
    ),
    (
        "wob-update.exe",
        "Windows on btrfs looks for updates, or installs one. Wait until that is done, then try again.",
    ),
    (
        "wob-logs.exe",
        "The program wob-logs is running. Close it, then try again.",
    ),
];

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;

fn folder() -> Result<PathBuf> {
    Ok(system::known_folder(&FOLDERID_ProgramFiles)?.join("Windows on btrfs"))
}

fn link() -> Result<PathBuf> {
    Ok(system::known_folder(&FOLDERID_CommonPrograms)?.join(format!("{NAME}.lnk")))
}

fn numbers(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

pub fn install(quiet: bool) -> Result<()> {
    ensure!(
        !FILES.is_empty(),
        "This copy of the program can only remove {NAME}"
    );
    ensure!(
        system::has_btrfs()?,
        "This Windows has no btrfs driver, so {NAME} can do nothing here"
    );
    let there = system::read(ENTRY, "DisplayVersion");
    if let (Some(there), Some(ours)) = (
        there.as_deref().and_then(numbers),
        VERSION.and_then(numbers),
    ) {
        ensure!(
            there <= ours,
            "A newer {NAME} is on this PC already. Nothing changed"
        );
    }
    let folder = folder()?;
    if !wait_until_closed(&folder, quiet)? {
        return Ok(());
    }
    put_files(&folder).context("The new files could not be written. Run this file again")?;
    register()?;
    if !quiet {
        Command::new(folder.join(MANAGER))
            .spawn()
            .context(MANAGER)?;
    }
    Ok(())
}

/// Every new file is whole on the disk before the first old one goes.
fn put_files(folder: &Path) -> Result<()> {
    let new = |name: &str| folder.join(format!("{name}.new"));
    for (name, data) in FILES {
        let path = new(name);
        fs::create_dir_all(path.parent().context("no folder")?)?;
        let mut file = fs::File::create(&path)?;
        io::Write::write_all(&mut file, data)?;
        file.sync_all()?;
    }
    for (name, _) in FILES {
        fs::rename(new(name), folder.join(name)).with_context(|| name.to_string())?;
    }
    Ok(())
}

/// Windows keeps the file of a program that runs. False when the person gives up.
fn wait_until_closed(folder: &Path, quiet: bool) -> Result<bool> {
    loop {
        let busy = RUNS.iter().find(|(name, _)| {
            // No rights to change anything, and yet Windows says whether the program runs.
            let open = fs::OpenOptions::new()
                .write(true)
                .share_mode(7)
                .open(folder.join(name));
            open.is_err_and(|e| {
                matches!(
                    e.raw_os_error(),
                    Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
                )
            })
        });
        let Some((_, what)) = busy else {
            return Ok(true);
        };
        ensure!(!quiet, "{what}");
        if !system::try_again(what) {
            return Ok(false);
        }
    }
}

/// The files are in their place, by this program or by the USB stick. Windows gets to know them.
pub fn register() -> Result<()> {
    let folder = folder()?;
    // Only the first time: somebody who turned them off keeps that. An older setup made only the line in the Start menu.
    if system::read(ENTRY, "DisplayName").is_none() && !link()?.exists() {
        snapshots(&folder, &["on", "--new"])
            .context("The daily snapshots could not be turned on")?;
    }
    system::make_link(
        &link()?,
        &folder.join(MANAGER),
        "Snapshots of Windows on btrfs",
    )
    .context("The Start menu got no line")?;
    let setup = folder.join(SETUP).display().to_string();
    let entry = [
        ("DisplayIcon", folder.join(MANAGER).display().to_string()),
        ("InstallLocation", folder.display().to_string()),
        ("Publisher", "Windows on btrfs".into()),
        ("UninstallString", format!("\"{setup}\" --remove")),
        (
            "QuietUninstallString",
            format!("\"{setup}\" --remove --quiet"),
        ),
        ("DisplayVersion", VERSION.unwrap_or("not a release").into()),
        // The last one: without a name, the next run does everything again.
        ("DisplayName", NAME.into()),
    ];
    system::write_number(ENTRY, "NoModify", 1)?;
    system::write_number(ENTRY, "NoRepair", 1)?;
    entry
        .iter()
        .try_for_each(|(name, text)| system::write(ENTRY, name, text))
}

fn snapshots(folder: &Path, daily: &[&str]) -> Result<()> {
    let output = Command::new(folder.join(SNAPSHOTS))
        .args(["settings", "--daily"])
        .args(daily)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

pub fn remove(quiet: bool) -> Result<()> {
    let question = "Remove WoB Manager from this PC?\n\nYour snapshots and settings stay, and the boot menu still shows \
                    the snapshots. Windows makes no new daily ones. The btrfs driver stays too, because Windows needs it to \
                    start.";
    let folder = folder()?;
    if !quiet && !system::ask(question) || !wait_until_closed(&folder, quiet)? {
        return Ok(());
    }
    if folder.join(SNAPSHOTS).exists() {
        snapshots(&folder, &["off"])
            .context("The daily snapshots could not be turned off, so nothing was removed")?;
    }
    absent(fs::remove_file(link()?))?;
    // Windows keeps the file of this program until it ends, but lets it move.
    let own = folder.join(SETUP);
    if own.exists() {
        system::delete_later(&own)?;
    }
    absent(fs::remove_dir_all(&folder)).context("Some files of WoB Manager are still there")?;
    // The settings stay: without the number of daily snapshots, the next setup would start with 7 and delete the rest.
    // Until here, the list of installed apps still offers to remove it.
    system::delete_key(ENTRY)?;
    if !quiet {
        system::tell("WoB Manager is removed.");
    }
    Ok(())
}

/// What is gone already is fine.
fn absent(done: io::Result<()>) -> io::Result<()> {
    done.or_else(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            Ok(())
        } else {
            Err(e)
        }
    })
}
