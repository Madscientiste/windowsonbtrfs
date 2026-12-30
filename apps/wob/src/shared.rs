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
    cuts::Cut,
    event::Event,
    project::{Project, Test},
    runner::{Script, remove_disks},
    timeline::{Answer, POWER_CUT, Plan, Timeline},
    ui::{Recorder, Ui},
};

/// No test is silent for this long, on top of the seconds that it asks for.
const SILENCE: Duration = Duration::from_secs(600);

pub struct Shared<'a> {
    /// What the user sees, such as "test same-name".
    pub task: String,
    pub tests: Vec<&'a Test>,
    pub vm: String,
    /// Instead of the seconds or the power cuts in each `test.toml`.
    pub number: Option<u64>,
    pub seed: u32,
    /// What the user types to run it again.
    pub rerun: Option<String>,
}

pub struct Found {
    /// One for each test, in the same order.
    pub answers: Vec<Answer>,
    pub run: PathBuf,
}

/// What went wrong for all the tests together.
pub enum Trouble {
    Windows(String),
    Disk(String),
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
        let start = told.timeline.start(self.plan())?.line();
        told.show(&start)?;
        let trouble = if self.tests.iter().any(|test| test.about.cuts.is_some()) {
            self.with_cuts(project, &run, &mut told)
        } else {
            self.without_cut(project, &run, &mut told)
        };
        if env::var_os("KEEP").is_none() {
            remove_disks(&run)?;
        }
        let trouble = trouble?;
        told.host("end")?;

        let answers = names.into_iter().map(|name| told.timeline.answer(name));
        let answers = blame(answers.collect(), trouble);
        ui.emit(&Event::Finished {
            task: &self.task,
            ok: answers.iter().all(|answer| *answer == Answer::Passed),
            seconds: told.timeline.elapsed().as_secs(),
            log: &told.log_path,
            rerun: self.rerun.as_deref(),
        });
        Ok(Found { answers, run })
    }

    pub fn number(&self, test: &Test) -> u64 {
        let own = test.about.cuts.or(test.about.seconds);
        self.number.or(own).unwrap_or(0)
    }

    fn plan(&self) -> Plan {
        let tests = self.tests.iter();
        Plan {
            vm: self.vm.clone(),
            seed: self.seed,
            tests: tests
                .map(|test| (test.name.clone(), self.number(test)))
                .collect(),
        }
    }

    fn make_job(&self, project: &Project, job: &Path) -> Result<()> {
        copy(&project.root.join("tools/lab/guest"), job)?;
        fs::rename(job.join("run-tests.ps1"), job.join("run.ps1"))?;
        let mut plan = String::new();
        for test in &self.tests {
            let folder = job.join(&test.name);
            copy(&test.dir, &folder)?;
            let prepare = test.dir.join("prepare.sh");
            if prepare.is_file() {
                let done = Command::new(&prepare).arg(&folder).output()?;
                let error = String::from_utf8_lossy(&done.stderr);
                anyhow::ensure!(done.status.success(), "{}: {error}", prepare.display());
            }
        }
        for (name, seconds) in self.plan().tests {
            plan += &format!("{name} {seconds} {}\r\n", self.seed);
        }
        Ok(fs::write(job.join("plan.txt"), plan)?)
    }

    pub fn first_start(&self, project: &Project, run: &Path) -> Script {
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        let mut windows = Script::new(
            "windows",
            project.root.join("tools/lab/vm.sh"),
            vec!["run".into(), self.vm.clone(), text(run.join("job"))],
        );
        windows.env.push(("RUN_DIR", text(run.join("vm"))));
        windows
    }

    fn without_cut(
        &self,
        project: &Project,
        run: &Path,
        told: &mut Told,
    ) -> Result<Option<Trouble>> {
        let windows = self.first_start(project, run);
        let silence = self.silence();
        if let Some(why) = told.follow(project, &windows, &run.join("vm"), silence, None)? {
            return Ok(Some(Trouble::Windows(why)));
        }
        Ok(self.check_disk(project, run, told)?.map(Trouble::Disk))
    }

    /// Returns what is wrong with the disk. Only btrfs can be checked.
    pub fn check_disk(
        &self,
        project: &Project,
        run: &Path,
        told: &mut Told,
    ) -> Result<Option<String>> {
        let of_btrfs = format!("vms/{}/freeldr.ini", self.vm);
        if !project.lab.join(of_btrfs).is_file() {
            return Ok(None);
        }
        let check = Script::new(
            "disk check",
            project.root.join("tools/lab/check-disk.sh"),
            vec![run.join("vm/disk.qcow2").to_string_lossy().into_owned()],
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

    pub fn silence(&self) -> Duration {
        let longest = self
            .tests
            .iter()
            .filter_map(|test| test.about.seconds)
            .max();
        SILENCE + Duration::from_secs(self.number.or(longest).unwrap_or(0))
    }
}

/// A test that passed may still have done what went wrong for all of them.
fn blame(mut answers: Vec<Answer>, trouble: Option<Trouble>) -> Vec<Answer> {
    let Some(trouble) = trouble else {
        return answers;
    };
    let failed = |answer: &Answer| matches!(answer, Answer::Failed(_));
    let blamed = match trouble {
        Trouble::Windows(_) if answers.iter().any(failed) => {
            Answer::Unclear("another test stopped Windows".into())
        }
        // Nobody knows which test did it.
        Trouble::Windows(why) | Trouble::Disk(why) => Answer::Failed(why),
    };
    let passed = |answer: &&mut Answer| **answer == Answer::Passed;
    for answer in answers.iter_mut().filter(passed) {
        *answer = blamed.clone();
    }
    answers
}

/// Keeps each moment in the timeline, and shows it.
pub struct Told<'a> {
    pub timeline: Timeline,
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

    /// What a script on Linux found about a test.
    pub fn linux(&mut self, test: &str, text: &str) -> Result<()> {
        let line = self.timeline.linux(test, text)?.line();
        self.show(&line)
    }

    /// Like pulling the plug.
    fn stop(&mut self, project: &Project, vm: &Path) -> Result<()> {
        let mut quit = Command::new(project.root.join("tools/lab/qmp.py"));
        let done = quit.arg(vm.join("qmp.sock")).arg("quit").output()?;
        // Such as "No space left on device", which makes the run worthless.
        for line in String::from_utf8_lossy(&done.stdout).lines() {
            self.host(line)?;
        }
        Ok(())
    }

    /// Reads the serial port until the VM stops, or until the time of the cut. Stops the VM itself when Windows says nothing for too long.
    pub fn follow(
        &mut self,
        project: &Project,
        windows: &Script,
        vm: &Path,
        silence: Duration,
        mut cut: Option<&mut Cut>,
    ) -> Result<Option<String>> {
        let mut port = Port::new(vm.join("serial.log"));
        let mut frozen = None;
        let (ok, lines) = thread::scope(|scope| {
            let script = scope.spawn(|| {
                let record = Recorder::default();
                let ok = windows.run(project, &record);
                ok.map(|ok| (ok, record.lines()))
            });
            let mut heard = self.timeline.elapsed();
            loop {
                let done = script.is_finished();
                let cut_now = cut.as_ref().is_some_and(|cut| cut.done);
                // The cut can fall inside a line.
                for line in port.lines(done && !cut_now)? {
                    heard = self.timeline.elapsed();
                    if let Some(moment) = self.timeline.serial(&line)? {
                        if let Some(cut) = &mut cut {
                            cut.hear(moment);
                        }
                        let line = moment.line();
                        self.show(&line)?;
                    }
                }
                if done {
                    break;
                }
                let elapsed = self.timeline.elapsed();
                if cut.as_mut().is_some_and(|cut| cut.now(elapsed)) {
                    self.stop(project, vm)?;
                    self.host(POWER_CUT)?;
                }
                if frozen.is_none() && self.timeline.elapsed() - heard > silence {
                    let text = format!("FAIL Windows said nothing for {} s", silence.as_secs());
                    self.host(&text)?;
                    frozen = Some(text);
                    self.stop(project, vm)?;
                }
                thread::sleep(Duration::from_millis(50));
            }
            script.join().expect("the thread of the VM does not panic")
        })?;
        fs::write(vm.with_file_name("vm.log"), lines.join("\n"))?;
        let wanted = match &cut {
            Some(cut) => cut.done,
            None => ok,
        };
        if wanted || frozen.is_some() {
            return Ok(frozen);
        }
        let last = lines.last().map_or("it printed nothing", String::as_str);
        let why = format!("FAIL {last}");
        self.host(&why)?;
        Ok(Some(why))
    }
}

/// What QEMU wrote from the serial port. The file does not exist at first.
struct Port {
    path: PathBuf,
    at: u64,
    rest: Vec<u8>,
}

impl Port {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            at: 0,
            rest: Vec::new(),
        }
    }

    /// The new whole lines, and also half a line at the end of everything.
    fn lines(&mut self, end: bool) -> Result<Vec<String>> {
        if let Ok(mut file) = File::open(&self.path) {
            file.seek(SeekFrom::Start(self.at))?;
            self.at += file.read_to_end(&mut self.rest)? as u64;
        }
        if end && !self.rest.is_empty() {
            self.rest.push(b'\n');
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
