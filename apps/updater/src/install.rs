//! Installs a release, step by step. Until the last step, Windows starts with the old driver.

use std::{
    fs::{self, OpenOptions},
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    thread::sleep,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, MOVEFILE_DELAY_UNTIL_REBOOT, MOVEFILE_REPLACE_EXISTING, MoveFileExW,
};
use wob_disk::{
    rights::{Descriptor, ONLY_ADMINISTRATORS_WRITE, make_folder},
    windows::{check, wide},
};

use crate::{
    check::{self, own_folder, save},
    driver,
    event::Event,
    loader,
    release::{DRIVER, File, LATER_PROGRAMS, PROGRAMS, Release, Version},
    say, web,
};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The snapshot shares its files with C:, but Windows writes a lot after an update.
const ROOM: u64 = 5_000_000_000;

pub fn install(version: Version) -> Result<Event> {
    let folder = check::downloads()?;
    let _turn = check::turn_of_one()?;
    let state = check::state()?;
    ensure!(
        !state.restart && state.hypervisor != "restart",
        "a change waits for a restart. Restart first"
    );
    let release = state
        .new
        .into_iter()
        .find(|new| new.version == version)
        .with_context(|| format!("version {version} is not on the list"))?;
    let need = release.size * 2 + ROOM;
    let free = free_space()?;
    ensure!(
        free >= need,
        "C: has only {:.1} GB free, and the update needs {:.1} GB. Delete something first",
        free as f64 / 1e9,
        need as f64 / 1e9
    );

    say(&Event::Step { name: "download" });
    check::clear(&folder)?;
    make_folder(&folder, &Descriptor::new(ONLY_ADMINISTRATORS_WRITE)?)?;
    for file in &release.files {
        let data = web::file(version, &file.name, file.size as usize)?;
        file.check(&data)?;
        save(&folder.join(&file.name), &data)?;
    }
    let running = driver::running()?;
    driver::can_start(&folder.join(DRIVER), &running)?;
    let loader_can = snapshot_program(&["list"])?["loader_can"]
        .as_u64()
        .unwrap_or(0);
    ensure!(
        // A new boot loader comes before the driver, and fits it.
        !release.loader_sums().is_empty() || u64::from(release.driver_needs) & !loader_can == 0,
        "the new driver needs a newer boot loader than the one of this PC, so nothing is installed"
    );

    say(&Event::Step { name: "snapshot" });
    take_snapshot("Before the update")?;

    say(&Event::Step { name: "install" });
    loader::install(&release, &folder)?;
    put(&release, &folder, &running)?;
    Ok(Event::Installed { version })
}

/// It only comes back when the PC did not restart. A program with unsaved work can stop a restart, because shutdown.exe
/// forces nothing with a time of 0.
pub fn restart() -> Result<Event> {
    let output = Command::new(r"C:\Windows\System32\shutdown.exe")
        .args(["/r", "/t", "0"])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("start shutdown.exe")?;
    ensure!(
        output.status.success(),
        "Windows refused to restart. {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    sleep(Duration::from_secs(60));
    bail!("the PC did not restart. Close your programs, and try again")
}

fn put(release: &Release, folder: &Path, running: &Path) -> Result<()> {
    let read = |file: &File| {
        let data = fs::read(folder.join(&file.name))?;
        file.check(&data).map(|()| data)
    };
    release.files.iter().try_for_each(|f| read(f).map(drop))?;
    let file = release.files.iter().find(|f| f.name == DRIVER);
    let file = file.context("the release has no driver")?;
    // The driver of the release may run already, when only the programs are new.
    let same = file.check(&fs::read(running)?).is_ok();
    let new = if same {
        running.to_owned()
    } else {
        driver::new_file(release.version, running)
    };
    if !same {
        remove_old_drivers(&new, running)?;
        save(&new, &read(file)?)?;
        file.check(&fs::read(&new)?)?;
        driver::write_note(running, &new)?;
    }
    // Each file is on the disk by now. This adds their names, before the registry has them.
    let volume = OpenOptions::new().read(true).write(true).open(r"\\.\C:")?;
    volume.sync_all().context("save C:")?;
    let before = driver::starts_next()?;
    let plan = || {
        if !same {
            driver::begin(running)?;
        }
        // The driver first: when the power goes off in between, the old programs offer this version again.
        let name = new.file_name().context("the driver has no name")?;
        driver::start_next(&format!(r"system32\drivers\{}", name.display()))?;
        replace_programs(release, folder)
    };
    if let Err(error) = plan() {
        driver::start_next(&before)?;
        if !same {
            driver::forget()?;
        }
        return Err(error);
    }
    // `check` tries again after the restart.
    driver::add_name().ok();
    check::tell_windows(release.version);
    driver::save_registry()
}

/// Windows does this early in its next start, when none of them runs. This program is the last one, so when it is new,
/// all of them are.
fn replace_programs(release: &Release, folder: &Path) -> Result<()> {
    let has = |name: &&str| release.files.iter().any(|f| f.name == *name);
    for name in LATER_PROGRAMS.into_iter().filter(has).chain(PROGRAMS) {
        let (from, to) = (folder.join(name), own_folder()?.join(name));
        check(
            unsafe {
                MoveFileExW(
                    wide(&from.display().to_string()).as_ptr(),
                    wide(&to.display().to_string()).as_ptr(),
                    MOVEFILE_DELAY_UNTIL_REBOOT | MOVEFILE_REPLACE_EXISTING,
                )
            },
            "plan the new programs",
        )?;
    }
    Ok(())
}

/// The one that runs now stays, for when the new one does not start. Each snapshot has its own files.
fn remove_old_drivers(new: &Path, running: &Path) -> Result<()> {
    for entry in fs::read_dir(driver::FOLDER)? {
        let path = entry?.path();
        let same = |other: &Path| path.as_os_str().eq_ignore_ascii_case(other.as_os_str());
        if driver::version(&path).is_some() && (same(new) || !same(running)) {
            fs::remove_file(&path).with_context(|| format!("delete {}", path.display()))?;
        }
    }
    Ok(())
}

pub fn take_snapshot(label: &str) -> Result<()> {
    let taken = snapshot_program(&["take", label])?;
    let list = snapshot_program(&["list"])?;
    let there = list["snapshots"].as_array().is_some_and(|all| {
        all.iter()
            .any(|s| s["id"] == taken["id"] && s["kind"] == "by_hand" && s["read_only"] == true)
    });
    ensure!(
        taken["event"] == "taken" && there,
        "the snapshot is not in the list, so nothing changed"
    );
    Ok(())
}

/// Runs wob-snapshot.exe, and gives back the last thing it said.
fn snapshot_program(args: &[&str]) -> Result<Value> {
    let output = Command::new(own_folder()?.join("wob-snapshot.exe"))
        .arg("--json")
        .args(args)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("start wob-snapshot.exe")?;
    let text = String::from_utf8(output.stdout)?;
    let last: Value = serde_json::from_str(
        text.lines()
            .last()
            .context("wob-snapshot.exe said nothing")?,
    )?;
    if last["event"] == "error" {
        bail!(
            "the snapshot failed, so nothing changed. {}",
            last["message"].as_str().unwrap_or_default()
        );
    }
    Ok(last)
}

fn free_space() -> Result<u64> {
    let mut free = 0;
    check(
        unsafe {
            GetDiskFreeSpaceExW(
                wide(r"C:\").as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut free,
            )
        },
        "ask how much space is free",
    )?;
    Ok(free)
}
