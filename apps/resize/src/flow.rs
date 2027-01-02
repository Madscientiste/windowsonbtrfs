//! The order of a resize, with a check after each change.

use std::{path::Path, thread::sleep, time::Duration};

use anyhow::{Result, bail, ensure};

use crate::{
    driver::{self, Balance},
    event::{Event, Reporter},
    rules::{self, State, Step},
    windows::{self, Volume},
};

pub fn show(drive: &str, reporter: &Reporter) -> Result<()> {
    let volume = Volume::open(drive)?;
    let (state, _) = windows::state(&volume)?;
    reporter.show(&state);
    Ok(())
}

pub fn grow(drive: &str, size: Option<u64>, copy_to: Option<&Path>, reporter: &Reporter) -> Result<()> {
    let _lock = windows::only_one()?;
    let volume = Volume::open(drive)?;
    let (state, _) = windows::state(&volume)?;
    let steps = state.grow(size)?;
    windows::correct(&state)?;
    run(&volume, &steps, copy_to, reporter)
}

pub fn shrink(drive: &str, size: u64, copy_to: Option<&Path>, reporter: &Reporter) -> Result<()> {
    let _lock = windows::only_one()?;
    let volume = Volume::open(drive)?;
    let (state, _) = windows::state(&volume)?;
    let steps = state.shrink(size)?;
    run(&volume, &steps, copy_to, reporter)
}

fn run(volume: &Volume, steps: &[Step], copy_to: Option<&Path>, reporter: &Reporter) -> Result<()> {
    let (mut state, mut device) = windows::state(volume)?;
    ensure!(
        !matches!(volume.balance()?, Balance::Running { .. }),
        "the driver is moving data on {} already. Wait until it is done",
        volume.drive
    );
    if steps.is_empty() {
        reporter.say(&Event::Step {
            name: &format!("Nothing to change: {} has this size already", state.drive),
        });
    }
    if steps.iter().any(|step| matches!(step, Step::Partition(_))) {
        let copy = windows::save_table(&state, copy_to)?;
        reporter.say(&Event::Step {
            name: &format!("The old partition table is saved in {}", copy.display()),
        });
    }
    for step in steps {
        match *step {
            Step::Partition(size) => partition(volume, &state, size, reporter)?,
            Step::FileSystem(size) => file_system(volume, device.id, size, reporter)?,
        }
        (state, device) = windows::state(volume)?;
    }
    reporter.say(&Event::Done {
        file_system: state.file_system,
        partition: state.partition.size,
    });
    Ok(())
}

fn partition(volume: &Volume, state: &State, size: u64, reporter: &Reporter) -> Result<()> {
    reporter.say(&Event::Step {
        name: &format!("The partition becomes {size} bytes"),
    });
    if size < state.partition.size {
        let on_disk = windows::superblock_on_disk(state)?;
        rules::may_cut(
            size,
            state.file_system,
            on_disk.total_bytes.max(on_disk.device_bytes),
        )?;
    }
    let after = windows::set_partition_size(state, size)?;
    // For tests/resize-cut, so a power cut can land right after the change.
    if let Some(pause) = std::env::var("WOB_RESIZE_PAUSE")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        sleep(Duration::from_secs(pause));
    }
    rules::compare(&state.others, &after, &state.partition, size)?;
    // Windows tells the driver in its own time.
    for _ in 0..50 {
        if volume
            .devices()?
            .first()
            .is_some_and(|d| d.max_size == size)
        {
            return Ok(());
        }
        sleep(Duration::from_millis(200));
    }
    bail!("the driver still does not see the new size of the partition")
}

fn file_system(volume: &Volume, device: u64, size: u64, reporter: &Reporter) -> Result<()> {
    reporter.say(&Event::Step {
        name: &format!("The file system becomes {size} bytes"),
    });
    if volume.resize(device, size)? {
        reporter.say(&Event::Step {
            name: "The driver moves the data that lies past the new end",
        });
        loop {
            sleep(Duration::from_secs(2));
            match volume.balance()? {
                Balance::Running { left, total } => reporter.say(&Event::Progress {
                    chunks_left: left,
                    chunks: total,
                }),
                Balance::Stopped => break,
                Balance::Failed(driver::STATUS_DISK_FULL) => bail!(
                    "there is not enough room below {size} bytes for the data. The sizes stay as they were"
                ),
                Balance::Failed(status) => bail!(
                    "the driver stopped moving data (status {status:#010x}). The sizes stay as they were"
                ),
            }
        }
    }
    volume.save()?;
    let now = volume.devices()?.first().map_or(0, |d| d.size);
    ensure!(
        now == size,
        "the driver made the file system {now} bytes, not {size}"
    );
    Ok(())
}
