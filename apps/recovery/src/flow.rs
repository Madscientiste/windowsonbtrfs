//! What each command does, step by step.

use std::{
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    thread::sleep,
    time::Duration,
};

use anyhow::{Context, Result, anyhow};

use crate::{
    event::{Event, Reporter},
    list::Disk,
    rules,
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
    reporter.say(&Event::List {
        runs_normal: disk.runs_normal,
        free: windows::free_space()?,
        snapshots: &disk.snapshots,
    });
    Ok(())
}

pub fn take(label: Option<String>, name: Option<String>, reporter: &Reporter) -> Result<()> {
    let label = label.unwrap_or_default();
    let label = rules::check_label(&label).map_err(|e| anyhow!(e))?;
    let name = name.unwrap_or_else(|| format!("{} {label}", windows::now()).trim_end().to_owned());
    let _turn = wait_for_turn()?;
    let path = Place::find()?.take(&name)?;
    reporter.say(&Event::Taken {
        path: windows::show(&path),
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
