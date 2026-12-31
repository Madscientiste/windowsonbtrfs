//! What each command does, step by step.

use std::{
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    thread::sleep,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};

use crate::{
    event::{Event, Reporter},
    list::Disk,
    remove,
    rules::{self, Daily, Snapshot},
    task,
    windows::{self, Place},
};

/// Two changes at the same time could count the same snapshot twice, so the second one waits. Windows opens the file
/// again when the first program ends, also when it crashes.
fn wait_for_turn() -> Result<File> {
    // Only an administrator can write in this folder.
    let file = Path::new(r"C:\Windows\wob-snapshots.lock");
    loop {
        match OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(file)
        {
            // 32: another program has it open
            Err(error) if error.raw_os_error() == Some(32) => sleep(Duration::from_millis(500)),
            other => return other.with_context(|| format!("open {}", file.display())),
        }
    }
}

pub fn list(reporter: &Reporter) -> Result<()> {
    let disk = Disk::read()?;
    let (free, settings) = (windows::free_space()?, task::settings()?);
    reporter.say(&Event::List {
        runs_normal: disk.runs_normal,
        free,
        paused: settings.daily && free < rules::ROOM,
        settings,
        snapshots: &disk.snapshots,
    });
    Ok(())
}

pub fn take(label: Option<String>, name: Option<String>, reporter: &Reporter) -> Result<()> {
    let label = label.unwrap_or_default();
    let label = rules::check_label(&label).map_err(|e| anyhow!(e))?;
    let name = name.unwrap_or_else(|| format!("{} {label}", windows::now()).trim_end().to_owned());
    let _turn = wait_for_turn()?;
    take_named(name, false, reporter)
}

fn take_named(name: String, daily: bool, reporter: &Reporter) -> Result<()> {
    let path = Place::find()?.take(&name, daily)?;
    let id = windows::snapshot_id(&path)?.context("the driver said yes, but took no snapshot")?;
    let path = windows::show(&path);
    reporter.say(&Event::Taken { id, name, path });
    Ok(())
}

pub fn delete(which: &str, reporter: &Reporter) -> Result<()> {
    let _turn = wait_for_turn()?;
    let disk = Disk::read()?;
    let mut matching = disk
        .snapshots
        .iter()
        .filter(|s| s.id.to_string() == which || s.name == which);
    let snapshot = matching.next().with_context(|| {
        format!("there is no snapshot \"{which}\". \"wob-snapshot list\" shows them")
    })?;
    if matching.next().is_some() {
        bail!(
            "two snapshots are named \"{which}\". Give the number from \"wob-snapshot list\" instead"
        );
    }
    if let Some(why) = snapshot.locked {
        bail!("this one can't be deleted. {why}");
    }
    remove(snapshot, reporter)
}

fn remove(snapshot: &Snapshot, reporter: &Reporter) -> Result<()> {
    let before = windows::free_space()?;
    remove::remove(&snapshot.path, &mut |files| {
        reporter.say(&Event::Progress { files })
    })
    .context("the snapshot is only half deleted. Delete it again to finish")?;
    let freed = windows::free_space()?.saturating_sub(before);
    reporter.say(&Event::Deleted {
        name: &snapshot.name,
        freed,
    });
    Ok(())
}

pub fn keep(reporter: &Reporter) -> Result<()> {
    let _turn = wait_for_turn()?;
    Place::find()?;
    windows::keep()?;
    reporter.say(&Event::Kept);
    Ok(())
}

pub fn daily(reporter: &Reporter) -> Result<()> {
    let _turn = wait_for_turn()?;
    let disk = Disk::read()?;
    let now = windows::now();
    match rules::daily(&disk.snapshots, now, windows::free_space()?) {
        Daily::DiskFull => {
            reporter.say(&Event::Skipped {
                reason: "C: has less than 10 GB free",
            });
            return Ok(());
        }
        Daily::Done => reporter.say(&Event::Skipped {
            reason: "there is one of today already",
        }),
        // When this fails, no old one goes.
        Daily::Take => {
            take_named(now.to_string(), true, reporter)?;
        }
    }
    let disk = Disk::read()?;
    for old in rules::too_old(&disk.snapshots, task::settings()?.keep as usize) {
        remove(old, reporter)?;
    }
    Ok(())
}

pub fn settings(daily: Option<bool>, keep: Option<u32>, reporter: &Reporter) -> Result<()> {
    if let Some(keep) = keep {
        task::set_keep(keep)?;
    }
    if let Some(on) = daily {
        task::set_daily(on)?;
    }
    reporter.say(&Event::Settings(task::settings()?));
    Ok(())
}
