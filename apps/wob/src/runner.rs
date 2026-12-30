use std::{
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Write, pipe},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};

use crate::{event::Event, project::Project, stop, ui::Ui};

/// One of the lab's scripts, ready to start.
pub struct Script {
    /// What the user sees, such as "test power-cut".
    pub task: String,
    pub path: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(&'static str, String)>,
    /// Exact command to run this task again alone.
    pub rerun: Option<String>,
    /// Show the script's output on pass too (used for benchmarks).
    pub show_output: bool,
}

impl Script {
    pub fn new(task: impl Into<String>, path: PathBuf, args: Vec<String>) -> Self {
        Self {
            task: task.into(),
            path,
            args,
            env: Vec::new(),
            rerun: None,
            show_output: false,
        }
    }

    /// Runs the script, sends its output as events, and keeps it in a log.
    /// Returns whether the script succeeded.
    pub fn run(&self, project: &Project, ui: &dyn Ui) -> Result<bool> {
        if cfg!(windows) {
            bail!("the lab does not run directly on Windows yet: use a Linux terminal in WSL 2");
        }
        let screen = Screen::reserve(project)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        // Short, because Linux refuses a socket path over 107 characters, and the VM puts two in there.
        // Two runs can start in the same second, but never on the same screen.
        let name = format!("{now}-{}-{}", screen.number, self.task.replace(' ', "-"));
        let logs = project.lab.join("logs");
        fs::create_dir_all(&logs)?;
        let log_path = logs.join(format!("{name}.log"));
        let mut log = File::create(&log_path)?;

        let run_dir = project.lab.join("runs").join(&name);

        // One pipe for both, so errors stay between the lines they belong to.
        let (reader, writer) = pipe()?;
        let start = Instant::now();
        let mut command = Command::new(&self.path);
        command
            .args(&self.args)
            .current_dir(&project.root)
            .env("LAB", &project.lab)
            .env("RUN_DIR", &run_dir)
            // Quibble can hang when Windows sees the Hyper-V features.
            .env("HYPERV", env::var("HYPERV").unwrap_or_else(|_| "0".into()))
            .env("VNC", screen.number.to_string())
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .stdout(writer.try_clone()?)
            .stderr(writer);
        let mut child = command
            .spawn()
            .with_context(|| format!("can't start {}", self.path.display()))?;
        // It still holds the writing end, and the loop below ends when nobody does.
        drop(command);
        stop::watch(child.id());

        let task = &self.task;
        let log_text = log_path.to_string_lossy().into_owned();
        ui.emit(&Event::Started {
            task,
            log: &log_text,
            rerun: self.rerun.as_deref(),
        });
        let mut shown = Vec::new();
        for line in BufReader::new(reader).split(b'\n') {
            // Windows writes some of its files with two bytes per character.
            let line = String::from_utf8_lossy(&line?).replace(['\0', '\r'], "");
            writeln!(log, "{line}")?;
            if self.show_output && !line.trim().is_empty() {
                shown.push(line.clone());
            }
            ui.emit(&Event::Output {
                task,
                log: &log_text,
                line: &line,
            });
        }
        let ok = child.wait()?.success();
        stop::unwatch(child.id());
        // They are large, and the logs say what happened. KEEP=1 leaves them for a closer look.
        if env::var_os("KEEP").is_none() {
            remove_disks(&run_dir).with_context(|| format!("clean {}", run_dir.display()))?;
        }
        ui.emit(&Event::Finished {
            task,
            ok,
            seconds: start.elapsed().as_secs(),
            log: &log_text,
            rerun: self.rerun.as_deref(),
        });
        if self.show_output && ok && !shown.is_empty() {
            ui.emit(&Event::Result {
                text: &shown.join("\n"),
            });
        }
        Ok(ok)
    }
}

/// Removes the virtual disks in a run's folder, and in the folders inside it.
fn remove_disks(dir: &Path) -> io::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            remove_disks(&path)?;
        } else if path
            .extension()
            .is_some_and(|kind| ["qcow2", "raw", "img"].iter().any(|disk| kind == *disk))
        {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// The number of a VM's screen, and so of its VNC port. No other `wob` takes it while this exists.
struct Screen {
    number: u16,
    _lock: File,
}

impl Screen {
    fn reserve(project: &Project) -> Result<Self> {
        let locks = project.lab.join("locks");
        fs::create_dir_all(&locks)?;
        // VNC=20 leaves the numbers below it to others.
        let first = match env::var("VNC") {
            Ok(number) => number.parse().context("VNC must be a number")?,
            Err(_) => 1,
        };
        for number in first..100 {
            let lock = File::create(locks.join(format!("screen-{number}")))?;
            // The port can also belong to a VM that was started without `wob`.
            if lock.try_lock().is_ok() && TcpListener::bind(("127.0.0.1", 5900 + number)).is_ok() {
                return Ok(Self {
                    number,
                    _lock: lock,
                });
            }
        }
        bail!("no screen number from {first} to 99 is free");
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    #[test]
    fn a_run_keeps_its_logs_and_not_its_disks() {
        let run = tempfile::tempdir().unwrap();
        let vm = run.path().join("vm");
        fs::create_dir(&vm).unwrap();
        for file in ["disk.qcow2", "job.img", "serial.log"] {
            fs::write(vm.join(file), "").unwrap();
        }
        super::remove_disks(run.path()).unwrap();
        let left: Vec<_> = fs::read_dir(&vm)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["serial.log"]);
    }

    #[test]
    fn a_run_without_a_folder_is_fine() {
        super::remove_disks("no-such-folder".as_ref()).unwrap();
    }
}
