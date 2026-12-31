//! What each command does, step by step.

use std::{
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};

use windows_sys::Win32::Storage::FileSystem::{
    FILE_WRITE_DATA, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

use crate::{
    event::{Event, Reporter},
    list::Disk,
    remove,
    rights::{self, Descriptor, ONLY_ADMINISTRATORS},
    rules::{self, Snapshot},
    windows::{self, Place},
};

const A_MINUTE: Duration = Duration::from_secs(60);

/// Two changes at the same time could count the same snapshot twice, so the second one waits. Windows opens the file
/// again when the first program ends, also when it crashes.
fn wait_for_turn(limit: Duration) -> Result<File> {
    // Only an administrator can write in this folder.
    let path = Path::new(r"C:\Windows\wob-snapshots.lock");
    let start = Instant::now();
    let file = loop {
        match OpenOptions::new()
            .access_mode(FILE_WRITE_DATA | READ_CONTROL | WRITE_DAC | WRITE_OWNER)
            .create(true)
            .truncate(false)
            .write(true)
            .share_mode(0)
            .open(path)
        {
            // 32: another program has it open
            Err(error) if error.raw_os_error() == Some(32) => ensure!(
                start.elapsed() < limit,
                "another change of the snapshots is still busy. Try again when it is done"
            ),
            other => break other.with_context(|| format!("open {}", path.display()))?,
        }
        sleep(Duration::from_millis(500));
    };
    // Another user who may read the file could hold it, and all of us would wait.
    rights::set(&file, &Descriptor::new(ONLY_ADMINISTRATORS)?).context("protect the lock")?;
    Ok(file)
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
    let _turn = wait_for_turn(A_MINUTE)?;
    let path = Place::find()?.take(&name)?;
    reporter.say(&Event::Taken {
        path: windows::show(&path),
    });
    Ok(())
}

pub fn delete(which: &str, reporter: &Reporter) -> Result<()> {
    let _turn = wait_for_turn(A_MINUTE)?;
    let disk = Disk::read()?;
    let mut matching = disk
        .snapshots
        .iter()
        .filter(|s| s.id.to_string() == which || s.name == which);
    let snapshot = matching.next().with_context(|| {
        format!("there is no snapshot \"{which}\". \"snapshot list\" shows them")
    })?;
    if matching.next().is_some() {
        bail!(
            "two snapshots are named \"{which}\". Give the number from \"snapshot list\" instead"
        );
    }
    if let Some(why) = snapshot.locked {
        bail!("this one can't be deleted. {why}");
    }
    remove(snapshot, reporter)
}

fn remove(snapshot: &Snapshot, reporter: &Reporter) -> Result<()> {
    remove::remove(snapshot, &mut |files| {
        reporter.say(&Event::Progress { files })
    })?;
    reporter.say(&Event::Deleted {
        name: &snapshot.name,
    });
    Ok(())
}

pub fn keep(reporter: &Reporter) -> Result<()> {
    let _turn = wait_for_turn(A_MINUTE)?;
    Place::find()?;
    windows::keep()?;
    reporter.say(&Event::Kept);
    Ok(())
}
