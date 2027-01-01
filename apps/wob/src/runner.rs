use std::{
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Write, pipe},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};

use crate::{
    commands::prove::read_files,
    event::Event,
    project::{Known, Project},
    silence::Silence,
    stop,
    timeline::Answer,
    ui::Ui,
    verdict::{is_failure_line, trouble},
};

/// One of the lab's scripts, ready to start.
pub struct Script {
    /// What the user sees, such as "test power-cut".
    pub task: String,
    pub path: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(&'static str, String)>,
    /// A job without a script of its own: a line with FAIL in its `results.txt` is a failure, except these.
    pub only_job: Option<Vec<Known>>,
    /// Exact command to run this task again alone.
    pub rerun: Option<String>,
    /// Show the script's output on pass too (used for benchmarks). Known failures always show.
    pub show_output: bool,
    /// For a test: how long it may be quiet. Only a test can end without a result.
    pub quiet: Option<Duration>,
    /// It starts no VM, so only the test itself can make it fail.
    pub quick: bool,
    /// It ends with 1 for a problem that it found. Any other error then means that it could not look.
    pub only_looks: bool,
}

impl Script {
    pub fn new(task: impl Into<String>, path: PathBuf, args: Vec<String>) -> Self {
        Self {
            task: task.into(),
            path,
            args,
            env: Vec::new(),
            only_job: None,
            rerun: None,
            show_output: false,
            quiet: None,
            quick: false,
            only_looks: false,
        }
    }

    /// Runs the script, sends its output as events, and keeps it in a log.
    /// Returns whether the script succeeded.
    pub fn run(&self, project: &Project, ui: &dyn Ui) -> Result<bool> {
        Ok(self.run_in(project, ui)?.0 == Answer::Passed)
    }

    /// Returns what it showed, and the folder of the run.
    pub fn run_in(&self, project: &Project, ui: &dyn Ui) -> Result<(Answer, PathBuf)> {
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
        let log = File::create(&log_path)?;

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
        let tell = |line: &str| {
            ui.emit(&Event::Output {
                task,
                log: &log_text,
                line,
            });
            writeln!(&log, "{line}")
        };
        let (sender, output) = mpsc::channel();
        thread::spawn(move || {
            let mut lines = BufReader::new(reader).split(b'\n');
            lines.try_for_each(|line| sender.send(line))
        });
        // The caller can give the script another folder.
        let folder = self.env.iter().find(|(name, _)| *name == "RUN_DIR");
        let folder = folder.map_or(run_dir.clone(), |(_, folder)| folder.into());
        let silence = Silence {
            project,
            log: &log_path,
            run: &folder,
            limit: self.quiet,
        };
        let (mut lines, mut shown) = (Vec::new(), Vec::new());
        let mut failed = false;
        let mut no_result = None;
        loop {
            match output.recv_timeout(Duration::from_millis(500)) {
                Ok(line) => {
                    // Windows writes some of its files with two bytes per character.
                    let line = String::from_utf8_lossy(&line?).replace(['\0', '\r'], "");
                    tell(&line)?;
                    if self.show_output && !line.trim().is_empty() {
                        shown.push(line.clone());
                    }
                    lines.push(line);
                }
                Err(RecvTimeoutError::Timeout) if no_result.is_none() => {
                    if silence.is_over() {
                        // What the script says after the stop is no failure of the test.
                        failed = lines.iter().any(|line| is_failure_line(line));
                        no_result = Some(silence.stop(child.id()));
                    }
                }
                Err(_) => break,
            }
        }
        let status = child.wait()?;
        if self.only_looks && !matches!(status.code(), Some(0 | 1)) {
            no_result = Some("it could not run".into());
        }
        let ok = status.success() && no_result.is_none();
        if let Some(known) = &self.only_job {
            let results = fs::read(run_dir.join("out/results.txt")).map(text);
            let check = |line: &str| line.starts_with("PASS") || line.starts_with("FAIL");
            // A job without this file throws an error when a check fails.
            if ok && results.as_ref().is_ok_and(|text| !text.lines().any(check)) {
                no_result = Some("it checked nothing".into());
            }
            for line in judge(&results.unwrap_or_default(), known, ok) {
                failed |= line.starts_with("FAIL");
                tell(&line)?;
                shown.push(line);
            }
        }
        if !ok && no_result.is_none() && self.quiet.is_some() && !self.quick {
            let mut files = Vec::new();
            let _ = read_files(&folder, &mut files);
            no_result = trouble(&lines, &files);
        } else if failed && let Some(why) = no_result.take() {
            tell(&format!("stopped: {why}"))?;
        }
        let (word, answer) = match no_result {
            Some(why) => {
                tell(&format!("no result: {why}"))?;
                ("no result", Answer::Unclear(why))
            }
            None if ok && !failed => ("passed", Answer::Passed),
            None => ("failed", Answer::Failed("FAIL its script".into())),
        };
        stop::unwatch(child.id());
        let seconds = start.elapsed().as_secs();
        writeln!(&log, "wob: {word} ({seconds}s)")?;
        // They are large, and the logs say what happened. KEEP=1 leaves them for a closer look.
        if env::var_os("KEEP").is_none() {
            remove_disks(&run_dir).with_context(|| format!("clean {}", run_dir.display()))?;
        }
        let ok = answer == Answer::Passed;
        ui.emit(&Event::Finished {
            task,
            ok,
            no_result: matches!(answer, Answer::Unclear(_)),
            seconds,
            log: &log_text,
            rerun: self.rerun.as_deref(),
        });
        if ok && !shown.is_empty() {
            ui.emit(&Event::Result {
                text: &shown.join("\n"),
            });
        }
        Ok((answer, run_dir))
    }
}

/// Windows writes some files with two bytes per character, and may put a mark in front.
fn text(mut bytes: Vec<u8>) -> String {
    bytes.retain(|byte| ![0, 0xfe, 0xff].contains(byte));
    String::from_utf8_lossy(&bytes).replace('\u{feff}', "")
}

/// The known failures of a job, then the new ones: a terminal keeps only the last lines.
/// A known one that does not fail any more is a failure too, so that the list stays true.
/// Only a job that `ended` well can say so: another one may have stopped before that check.
fn judge(results: &str, known: &[Known], ended: bool) -> Vec<String> {
    let failures = || results.lines().filter(|line| line.starts_with("FAIL"));
    let error = |line: &str, known: &Known| {
        let rest = line.strip_prefix("FAIL")?.trim_start();
        let rest = rest.strip_prefix(&known.check)?;
        (rest.is_empty() || rest.starts_with("  ")).then(|| rest.trim().to_owned())
    };
    let expected = |line: &str, known: &Known| {
        error(line, known)
            .is_some_and(|error| format!("{error} ").contains(&format!("{} ", known.says)))
    };
    let mut told = Vec::new();
    let mut gone = Vec::new();
    for known in known {
        let Known { check, says, page } = known;
        if failures().any(|line| expected(line, known)) {
            told.push(format!("known: {check}: {says} See {page}"));
        } else if ended && !failures().any(|line| error(line, known).is_some()) {
            gone.push(format!(
                "FAIL  {check}  no longer fails, so take it off the list in test.toml"
            ));
        }
    }
    let new = failures().filter(|line| !known.iter().any(|known| expected(line, known)));
    told.extend(new.map(str::to_owned));
    told.extend(gone);
    told
}

/// Removes the virtual disks in a run's folder, and in the folders inside it.
pub fn remove_disks(dir: &Path) -> io::Result<()> {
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

    use crate::project::Known;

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
    fn only_a_known_failure_is_no_failure() {
        let known = [Known {
            check: "chkdsk".into(),
            says: "The type is RAW.".into(),
            page: "docs/x.md".into(),
        }];
        let judge = |results: &str| super::judge(results, &known, true).join("; ");
        let (raw, good) = (
            "FAIL  chkdsk  exit 3 The type is RAW. No chkdsk",
            "known: chkdsk: The type is RAW. See docs/x.md",
        );
        assert_eq!(judge(&format!("PASS  one\n{raw}")), good);
        // The new failure comes last, where a terminal shows it.
        let new = judge(&format!("FAIL  chkdsk two  no\n{raw}"));
        assert_eq!(new, format!("{good}; FAIL  chkdsk two  no"));
        let ntfs = "FAIL  chkdsk  The type is NTFS. Windows has found problems";
        assert_eq!(judge(ntfs), ntfs);
        assert!(judge("PASS  chkdsk  ").starts_with("FAIL  chkdsk  no longer"));
        assert!(judge("").starts_with("FAIL  chkdsk  no longer"));
        assert!(super::judge("PASS  one", &known, false).is_empty());
    }

    #[test]
    fn a_failure_counts_in_every_encoding() {
        let wide = "\u{feff}FAIL  one"
            .encode_utf16()
            .flat_map(u16::to_le_bytes);
        assert_eq!(super::text(wide.collect()), "FAIL  one");
        assert_eq!(super::text("\u{feff}FAIL  é".into()), "FAIL  é");
    }

    #[test]
    fn a_run_without_a_folder_is_fine() {
        super::remove_disks("no-such-folder".as_ref()).unwrap();
    }
}
