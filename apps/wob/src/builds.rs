//! Builds a driver and a boot loader from a `Source`, and makes the VM that has both. What exists is used again.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, bail};

use crate::{
    event::Event,
    lanes::Lane,
    project::Project,
    runner::Script,
    source::{Source, short_hash},
    stop,
    ui::{Recorder, Ui},
};

/// VMs that stay for the next time. Each holds about 500 MB.
const KEEP: usize = 4;

pub struct Build {
    /// `BUILD` of the lab's scripts.
    name: String,
    base: String,
    driver: PathBuf,
    loader: PathBuf,
}

impl Build {
    /// Builds what is missing. `tools` has the lab's scripts, and is the same for both drivers.
    pub fn of(project: &Project, source: &Source, tools: &Source, base: &str) -> Result<Self> {
        let id = |path| source.id(&project.root, path);
        let define = std::env::var("DEFINE").unwrap_or_default();
        // The driver holds this crate too.
        let core = id("crates/btrfs-format")?;
        let driver = short_hash(&format!("{} {core} {define}", id("system/driver")?))?;
        let loader = short_hash(&(id("system/bootloader")? + &id("tools/lab/env.sh")?))?;

        let disk = project.lab.join("vms").join(base).join("disk.qcow2");
        let disk = fs::metadata(&disk).with_context(|| format!("no disk at {}", disk.display()))?;
        let changed = disk.modified()?.duration_since(SystemTime::UNIX_EPOCH)?;
        let mut vm = format!("{driver} {loader} {base} {} {changed:?}", disk.len());
        // What decides how a VM is made.
        vm += &tools.id(&project.root, "tools/lab")?;

        let build = Self {
            name: format!("wob-{}", short_hash(&vm)?),
            base: base.to_owned(),
            driver: project.lab.join(format!("winbtrfs-wob-{driver}")),
            loader: project.lab.join(format!("bootloader-wob-{loader}")),
        };
        let files = tempfile::tempdir()?;
        for (dir, script) in [
            (&build.driver, "system/driver/build.sh"),
            (&build.loader, "system/bootloader/build.sh"),
        ] {
            // The scripts write their output in place, so a stopped build leaves half a file.
            let done = dir.join("wob-done");
            let _alone = lock(project, dir, false)?;
            if done.is_file() {
                continue;
            }
            if !files.path().join(script).is_file() {
                source.export(&project.root, files.path())?;
            }
            let folder = name(dir);
            let (_, part) = folder.split_once('-').expect("both names have a dash");
            let mut build = Script::new(
                format!("build {part}"),
                files.path().join(script),
                Vec::new(),
            );
            build.env.push(("BUILD", part.to_owned()));
            let cache = project.lab.join("cache");
            let rest = cache.join(format!("bootloader-build-{part}"));
            // CMake refuses the folder that a stopped build left.
            remove(&rest)?;
            run(project, &build)?;
            remove(&rest)?;
            File::create(done)?;
        }
        Ok(build)
    }

    pub fn vm(&self) -> String {
        format!("{}-{}", self.base, self.name)
    }

    /// Makes the VM if it does not exist. Nobody removes it while the returned file is open.
    pub fn make_vm(&self, project: &Project, ui: &dyn Ui) -> Result<File> {
        let dir = project.lab.join("vms").join(self.vm());
        loop {
            let shared = lock(project, &dir, true)?;
            if dir.join("os.txt").is_file() {
                shared.set_modified(SystemTime::now())?;
                return Ok(shared);
            }
            drop(shared);
            let _alone = lock(project, &dir, false)?;
            if dir.join("os.txt").is_file() {
                continue;
            }
            let script = project.root.join("tools/lab/update-driver.sh");
            let mut update = Script::new("make vm", script, vec![self.base.clone()]);
            update.env.push(("BUILD", self.name.clone()));
            update
                .env
                .push(("DRIVER_DIR", self.driver.to_string_lossy().into_owned()));
            update
                .env
                .push(("LOADER_DIR", self.loader.to_string_lossy().into_owned()));
            let _lane = Lane::wait(project, ui)?;
            run(project, &update)?;
        }
    }
}

/// A VM with the driver and the boot loader of the files as they are now, and the lock that keeps it.
pub fn mine(project: &Project, ui: &dyn Ui, base: &str) -> Result<(String, File)> {
    project.check_vm(base)?;
    let _base = keep(project, base)?;
    forget_old(project)?;
    let start = Instant::now();
    let now = Source::now(&project.root)?;
    let build = Build::of(project, &now, &now, base)?;
    let lock = build.make_vm(project, ui)?;
    let summary = format!(
        "has your driver and boot loader, ready in {}s",
        start.elapsed().as_secs()
    );
    ui.emit(&Event::Item {
        kind: "vm",
        name: &build.vm(),
        summary: &summary,
    });
    Ok((build.vm(), lock))
}

/// Removes the VMs that `Build` made, except the ones used last. The lab's own script refuses one that another VM needs.
pub fn forget_old(project: &Project) -> Result<()> {
    let mut old = Vec::new();
    for entry in fs::read_dir(project.lab.join("vms"))? {
        let dir = entry?.path();
        let build = fs::read_to_string(dir.join("build")).unwrap_or_default();
        let build = build.trim();
        // A person can name a build "wob-fix".
        let hash = build.strip_prefix("wob-").unwrap_or_default();
        let ours = hash.len() == 8 && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
        if ours && name(&dir).ends_with(&format!("-{build}")) {
            let used = fs::metadata(lock_path(project, &dir)).and_then(|lock| lock.modified());
            old.push((
                used.unwrap_or(SystemTime::UNIX_EPOCH),
                dir,
                build.to_owned(),
            ));
        }
    }
    old.sort();
    old.truncate(old.len().saturating_sub(KEEP));
    for (_, dir, build) in old {
        let lock = open_lock(project, &dir)?;
        if lock.try_lock().is_ok() {
            Command::new("bash")
                .args([
                    "-c",
                    r#". tools/lab/env.sh; make_room "$1""#,
                    "_",
                    &name(&dir),
                ])
                .current_dir(&project.root)
                .env("LAB", &project.lab)
                .env("BUILD", build)
                .output()?;
        }
    }
    Ok(())
}

/// Nobody removes the VM while the returned file is open. It may not exist: the quick tests need none.
pub fn keep(project: &Project, vm: &str) -> Result<File> {
    let lock = lock(project, &project.lab.join("vms").join(vm), true)?;
    lock.set_modified(SystemTime::now())?;
    Ok(lock)
}

fn remove(dir: &Path) -> Result<()> {
    if dir.is_dir() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

fn run(project: &Project, script: &Script) -> Result<()> {
    let record = Recorder::default();
    if !script.run(project, &record)? {
        let last = record.lines().pop().unwrap_or_default();
        bail!("{} failed: {last}\nlog: {}", script.task, record.log());
    }
    Ok(())
}

fn lock(project: &Project, dir: &Path, shared: bool) -> Result<File> {
    let file = open_lock(project, dir)?;
    loop {
        let free = if shared {
            file.try_lock_shared()
        } else {
            file.try_lock()
        };
        if free.is_ok() {
            return Ok(file);
        }
        if stop::requested() {
            bail!("stopped");
        }
        sleep(Duration::from_millis(100));
    }
}

/// The time of this file says when the VM was last used, so opening it changes nothing.
fn open_lock(project: &Project, dir: &Path) -> Result<File> {
    fs::create_dir_all(project.lab.join("locks"))?;
    let mut file = File::options();
    file.create(true).truncate(false).write(true);
    Ok(file.open(lock_path(project, dir))?)
}

fn lock_path(project: &Project, dir: &Path) -> PathBuf {
    project.lab.join("locks").join(name(dir))
}

fn name(dir: &Path) -> String {
    dir.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
