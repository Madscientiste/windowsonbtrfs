//! What each command does, step by step.

use std::{
    fs::{self, File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};

use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

use crate::{
    event::{Event, Reporter},
    list::Disk,
    node::Node,
    once, remove, restart,
    rights::{self, Descriptor, ONLY_ADMINISTRATORS},
    rules::{self, Daily, Kind, Snapshot},
    task,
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
    let mut disk = Disk::read()?;
    let ((free, size), settings) = (windows::space()?, task::settings()?);
    for (id, what) in rules::stay(&disk.snapshots, settings.keep) {
        let mut all = disk.snapshots.iter_mut();
        if let Some(snapshot) = all.find(|s| s.id == id) {
            snapshot.kept_for = Some(what);
        }
    }
    let loader = restart::loader();
    let can = loader.as_ref().map_or(0, |l| l.can);
    reporter.say(&Event::List {
        version: option_env!("WOB_VERSION"),
        runs_normal: disk.runs_normal,
        free,
        size,
        paused: settings.daily && free < rules::ROOM,
        settings,
        loader_can: can,
        can_start_once: can & once::START_ONCE != 0,
        loader: loader.map(|l| l.build),
        restart_waits: restart::waits_for_restart(),
        snapshots: &disk.snapshots,
    });
    Ok(())
}

pub fn take(label: Option<String>, name: Option<String>, reporter: &Reporter) -> Result<()> {
    let label = label.unwrap_or_default();
    let label = rules::check_label(&label).map_err(|e| anyhow!(e))?;
    let name = name.unwrap_or_else(|| format!("{} {label}", windows::now()).trim_end().to_owned());
    let _turn = wait_for_turn(A_MINUTE)?;
    take_named(name, false, reporter)?;
    if let Ok(disk) = Disk::read() {
        clean_old(&disk.snapshots);
    }
    Ok(())
}

fn take_named(name: String, daily: bool, reporter: &Reporter) -> Result<()> {
    let path = Place::find()?.take(&name, daily)?;
    let id = Node::open(&path, 0)?
        .snapshot()
        .context("the driver said yes, but took no snapshot")?;
    remove_big_files(&path, id).context("make the snapshot read-only again")?;
    let path = windows::show(&path);
    reporter.say(&Event::Taken { id, name, path });
    Ok(())
}

/// Windows makes them again at each start. Their copies are worth nothing, and take many GB. While a snapshot shares the
/// page file, the driver also allows no crash dump there.
const MADE_AGAIN: [&str; 3] = ["pagefile.sys", "hiberfil.sys", "swapfile.sys"];

fn remove_big_files(snapshot: &Path, id: u64) -> Result<()> {
    let open = |access| {
        Node::open(snapshot, access)
            .ok()
            .filter(|top| top.snapshot() == Some(id))
    };
    let has = |top: &Node, name| matches!(top.find(&[name], 0), Ok(Some(_)));
    // A snapshot with these files is still good, so only one that stays writable is an error.
    let Some(top) = open(FILE_WRITE_ATTRIBUTES) else {
        return Ok(());
    };
    let there = MADE_AGAIN.iter().any(|name| has(&top, name));
    if !top.is_read_only() || !there || top.set_read_only(false).is_err() {
        return Ok(());
    }
    if let Some(writable) = open(0) {
        for name in MADE_AGAIN {
            if let Ok(Some(file)) = writable.find(&[name], DELETE | FILE_WRITE_ATTRIBUTES) {
                let _ = file.delete();
            }
        }
    }
    Ok(top.set_read_only(true)?)
}

/// For the snapshots from before this program left these files out. The new snapshot is good, so nothing here is an error.
fn clean_old(snapshots: &[Snapshot]) {
    for old in snapshots.iter().filter(|s| rules::is_our_own(s)) {
        let _ = remove_big_files(&old.path, old.id);
    }
}

pub fn delete(which: &str, reporter: &Reporter) -> Result<()> {
    let _turn = wait_for_turn(A_MINUTE)?;
    let disk = Disk::read()?;
    let snapshot = find(&disk, which)?;
    if let Some(why) = snapshot.locked {
        bail!("this one can't be deleted. {why}");
    }
    remove(snapshot, reporter)
}

fn find<'a>(disk: &'a Disk, which: &str) -> Result<&'a Snapshot> {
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
    Ok(snapshot)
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

/// A daily one is one without a label. So with a label it is like one by hand, also for an older version of this program.
pub fn name(which: &str, label: &str, reporter: &Reporter) -> Result<()> {
    let label = rules::check_label(label).map_err(|e| anyhow!(e))?;
    ensure!(!label.is_empty(), "give it a name");
    let _turn = wait_for_turn(A_MINUTE)?;
    let disk = Disk::read()?;
    let snapshot = find(&disk, which)?;
    ensure!(
        snapshot.kind == Kind::Daily && !snapshot.running,
        "only a daily snapshot can get a name"
    );
    let name = format!("{} {label}", snapshot.name);
    let path = snapshot.path.with_file_name(&name);
    ensure!(!path.exists(), "a snapshot named \"{name}\" exists already");
    fs::rename(&snapshot.path, &path)
        .with_context(|| format!("rename {}", windows::show(&snapshot.path)))?;
    reporter.say(&Event::Named {
        id: snapshot.id,
        name,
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

/// The other changes wait until the PC restarts, or until this gives up.
pub fn start(which: &str, wait: u64, reporter: &Reporter) -> Result<()> {
    let _turn = wait_for_turn(A_MINUTE)?;
    let disk = Disk::read()?;
    let snapshot = find(&disk, which)?;
    if let Some(why) = once::refusal(snapshot) {
        bail!("this one can't start. {why}");
    }
    ensure!(
        restart::loader().is_some_and(|l| l.can & once::START_ONCE != 0),
        "the boot loader is too old for this. Restart, and choose the snapshot in the boot menu"
    );
    let id = Node::open(Path::new(windows::DRIVE), 0)
        .and_then(|drive| drive.disk())
        .context("ask the driver which disk C: is")?;
    reporter.say(&Event::Restarting);
    restart::start(&id, snapshot.id, Duration::from_secs(wait))
}

/// Windows can end `start` during a restart that the user then cancels. Its choice must not wait for a later restart, so
/// every other run of this program removes it. While `start` still waits, it has the lock.
pub fn forget_choice() {
    if Place::find().is_ok()
        && restart::is_chosen()
        && let Ok(_turn) = wait_for_turn(Duration::ZERO)
    {
        let _ = restart::forget();
    }
}

pub fn daily(reporter: &Reporter) -> Result<()> {
    let _turn = wait_for_turn(60 * A_MINUTE)?;
    let disk = Disk::read()?;
    let now = windows::now();
    let mut keep = task::settings()?.keep;
    let free = windows::space()?.0;
    match rules::daily(&disk.snapshots, disk.runs_normal, now, free) {
        Daily::NotNormal => {
            reporter.say(&Event::Skipped {
                reason: "a snapshot runs now, and is not kept",
            });
            return Ok(());
        }
        Daily::DiskFull => {
            reporter.say(&Event::Skipped {
                reason: "C: has less than 10 GB free",
            });
            keep.daily = u32::MAX;
        }
        Daily::Done => reporter.say(&Event::Skipped {
            reason: "there is one of today already",
        }),
        // When this fails, no old one goes.
        Daily::Take => {
            take_named(now.to_string(), true, reporter)?;
        }
    }
    // It also repairs who can change this folder.
    Place::find()?.open_folder(true)?;
    let disk = Disk::read()?;
    clean_old(&disk.snapshots);
    let mut failed = vec![];
    for old in rules::too_old(&disk.snapshots, keep) {
        if let Err(error) = remove(old, reporter) {
            failed.push(format!("{}: {error:#}", old.name));
        }
    }
    ensure!(
        failed.is_empty(),
        "not all old snapshots are deleted. {}",
        failed.join(". ")
    );
    Ok(())
}

pub fn settings(daily: Option<bool>, keep: [Option<u32>; 3], reporter: &Reporter) -> Result<()> {
    task::set_keep(keep)?;
    if let Some(on) = daily {
        if on {
            // Before another user makes them.
            Place::find()?.open_folder(true)?;
        }
        task::set_daily(on)?;
    }
    reporter.say(&Event::Settings(task::settings()?));
    Ok(())
}
