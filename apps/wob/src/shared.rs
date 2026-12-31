//! Runs tests of the new shape (`tests/NAME/test.ps1`) in one Windows, one after the other, with one timeline.

use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{self, Command},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;

use crate::{
    event::Event,
    project::{Project, Test},
    runner::{Script, remove_disks},
    timeline::{Answer, Timeline},
    ui::{Recorder, Ui},
};

pub struct Shared<'a> {
    /// What the user sees, such as "test same-name".
    pub task: String,
    pub tests: Vec<&'a Test>,
    pub vm: String,
    /// Instead of the seconds in each `test.toml`.
    pub seconds: Option<u64>,
    /// What the user types to run it again.
    pub rerun: Option<String>,
}

pub struct Found {
    /// One for each test, in the same order.
    pub answers: Vec<Answer>,
    pub run: PathBuf,
}

impl Shared<'_> {
    pub fn run(&self, project: &Project, ui: &dyn Ui) -> Result<Found> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let count = COUNT.fetch_add(1, Ordering::SeqCst);
        // Short: Linux refuses a socket path over 107 characters.
        let name = format!("{now}-{}-{count}-tests", process::id());
        let run = project.lab.join("runs").join(&name);
        let log = project.lab.join("logs").join(format!("{name}.log"));
        fs::create_dir_all(run.join("job"))?;
        fs::create_dir_all(log.with_file_name(""))?;
        self.make_job(project, &run.join("job"))?;

        let mut told = Told {
            timeline: Timeline::new(&run)?,
            log: File::create(&log)?,
            task: &self.task,
            log_path: log.to_string_lossy().into_owned(),
            ui,
        };
        ui.emit(&Event::Started {
            task: &self.task,
            log: &told.log_path,
            rerun: self.rerun.as_deref(),
        });
        let names: Vec<_> = self.tests.iter().map(|test| test.name.as_str()).collect();
        told.host(format!("start of {}, tests: {}", self.vm, names.join(", ")))?;
        let trouble = self.windows_and_disk(project, &run, &mut told);
        if env::var_os("KEEP").is_none() {
            remove_disks(&run)?;
        }
        let trouble = trouble?;
        told.host("end")?;

        let judge = |name: &&str| match (told.timeline.answer(name), &trouble) {
            (Answer::Passed, Some(why)) => Answer::Failed(why.clone()),
            (answer, _) => answer,
        };
        let answers: Vec<_> = names.iter().map(judge).collect();
        for (name, answer) in names.iter().zip(&answers) {
            if let Answer::Failed(why) | Answer::Unclear(why) = answer {
                told.host(format!("{name}: {why}"))?;
            }
        }
        ui.emit(&Event::Finished {
            task: &self.task,
            ok: answers.iter().all(|answer| *answer == Answer::Passed),
            seconds: told.timeline.elapsed().as_secs(),
            log: &told.log_path,
            rerun: self.rerun.as_deref(),
        });
        Ok(Found { answers, run })
    }

    fn make_job(&self, project: &Project, job: &Path) -> Result<()> {
        copy(&project.root.join("tools/lab/guest"), job)?;
        fs::rename(job.join("run-tests.ps1"), job.join("run.ps1"))?;
        let mut plan = String::new();
        for test in &self.tests {
            copy(&test.dir, &job.join(&test.name))?;
            let seconds = self.seconds.or(test.about.seconds).unwrap_or(0);
            plan += &format!("{} {seconds}\r\n", test.name);
        }
        Ok(fs::write(job.join("plan.txt"), plan)?)
    }

    fn windows_and_disk(
        &self,
        project: &Project,
        run: &Path,
        told: &mut Told,
    ) -> Result<Option<String>> {
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        let vm = run.join("vm");
        let mut windows = Script::new(
            "windows",
            project.root.join("tools/lab/vm.sh"),
            vec!["run".into(), self.vm.clone(), text(run.join("job"))],
        );
        windows.env.push(("RUN_DIR", text(vm.clone())));
        windows
            .env
            .push(("RUN_TIMEOUT", format!("{}s", 600 + self.asked())));
        if let Some(trouble) = told.follow(project, &windows, &vm)? {
            return Ok(Some(trouble));
        }
        let of_btrfs = format!("vms/{}/freeldr.ini", self.vm);
        if !project.lab.join(of_btrfs).is_file() {
            return Ok(None);
        }
        let check = Script::new(
            "disk check",
            project.root.join("tools/lab/check-disk.sh"),
            vec![text(vm.join("disk.qcow2"))],
        );
        let record = Recorder::default();
        let sound = check.run(project, &record)?;
        fs::write(run.join("disk-check.txt"), record.lines().join("\n"))?;
        if sound {
            told.host("the disk is sound")?;
            return Ok(None);
        }
        let lines = record.lines();
        let error = lines.iter().rfind(|line| line.contains("error"));
        let last = error.or(lines.last()).map_or("", String::as_str);
        let why = format!("FAIL disk check: {last}");
        told.host(&why)?;
        Ok(Some(why))
    }

    /// The seconds that the tests ask for.
    fn asked(&self) -> u64 {
        let seconds = |test: &&Test| self.seconds.or(test.about.seconds);
        self.tests.iter().filter_map(seconds).sum()
    }
}

/// Keeps each moment in the timeline, and shows it.
struct Told<'a> {
    timeline: Timeline,
    log: File,
    log_path: String,
    task: &'a str,
    ui: &'a dyn Ui,
}

impl Told<'_> {
    fn host(&mut self, text: impl Into<String>) -> Result<()> {
        let line = self.timeline.host(text)?.line();
        self.show(&line)
    }

    fn show(&mut self, line: &str) -> Result<()> {
        writeln!(self.log, "{line}")?;
        self.ui.emit(&Event::Output {
            task: self.task,
            log: &self.log_path,
            line,
        });
        Ok(())
    }

    /// Reads the serial port until the VM stops.
    fn follow(&mut self, project: &Project, windows: &Script, vm: &Path) -> Result<Option<String>> {
        let mut port = Port {
            path: vm.join("serial.log"),
            ..Default::default()
        };
        let (ok, lines) = thread::scope(|scope| {
            let script = scope.spawn(|| {
                let record = Recorder::default();
                let ok = windows.run(project, &record);
                ok.map(|ok| (ok, record.lines()))
            });
            loop {
                let done = script.is_finished();
                for line in port.lines()? {
                    if let Some(moment) = self.timeline.serial(&line)? {
                        let line = moment.line();
                        self.show(&line)?;
                    }
                }
                if done {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            script.join().expect("the thread of the VM does not panic")
        })?;
        fs::write(vm.with_file_name("vm.log"), lines.join("\n"))?;
        if ok {
            return Ok(None);
        }
        let last = lines.last().map_or("it printed nothing", String::as_str);
        let why = format!("FAIL {last}");
        self.host(&why)?;
        Ok(Some(why))
    }
}

/// What QEMU wrote from the serial port. The file does not exist at first.
#[derive(Default)]
struct Port {
    path: PathBuf,
    at: u64,
    rest: Vec<u8>,
}

impl Port {
    /// The new whole lines.
    fn lines(&mut self) -> Result<Vec<String>> {
        if let Ok(mut file) = File::open(&self.path) {
            file.seek(SeekFrom::Start(self.at))?;
            self.at += file.read_to_end(&mut self.rest)? as u64;
        }
        let whole = self.rest.iter().rposition(|byte| *byte == b'\n');
        let lines = self.rest.drain(..whole.map_or(0, |last| last + 1));
        let lines = String::from_utf8_lossy(&lines.collect::<Vec<_>>()).into_owned();
        Ok(lines.lines().map(Into::into).collect())
    }
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let done = Command::new("cp").arg("-rT").args([from, to]).status()?;
    anyhow::ensure!(done.success(), "can't copy {}", from.display());
    Ok(())
}
