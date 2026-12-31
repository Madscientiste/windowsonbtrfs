//! Runs tests of the new shape (`tests/NAME/test.ps1`) in one Windows, one after the other, with one timeline.

use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{self, Command},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;

use crate::{
    cuts::Cut,
    event::Event,
    project::{Project, Test},
    runner::{Script, remove_disks},
    timeline::{Answer, POWER_CUT, Timeline},
    ui::{Recorder, Ui},
};

pub struct Shared<'a> {
    /// What the user sees, such as "test same-name".
    pub task: String,
    pub tests: Vec<&'a Test>,
    pub vm: String,
    /// Instead of the seconds or the power cuts in each `test.toml`.
    pub number: Option<u64>,
    /// What the user types to run it again.
    pub rerun: Option<String>,
}

/// What went wrong for all the tests together.
pub enum Trouble {
    /// The answer of each test when none of them is to blame.
    Windows(Answer),
    Disk(String),
}

impl Shared<'_> {
    /// Returns the answer of each test, in the same order, and the folder of the run.
    pub fn run(&self, project: &Project, ui: &dyn Ui) -> Result<(Vec<Answer>, PathBuf)> {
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
        let trouble = if self.tests.iter().any(|test| test.about.cuts.is_some()) {
            self.with_cuts(project, &run, &mut told)
        } else {
            let windows = self.first_start(project, &run);
            self.windows_and_disk(project, &run, &windows, &mut told, None)
        };
        if env::var_os("KEEP").is_none() {
            remove_disks(&run)?;
        }
        let trouble = trouble?;
        told.host("end")?;

        let answers = names.iter().map(|name| told.timeline.answer(name));
        let answers = blame(answers.collect(), trouble);
        for (name, answer) in names.iter().zip(&answers) {
            if let Answer::Failed(why) | Answer::Unclear(why) = answer {
                told.host(format!("{name}: {why}"))?;
            }
        }
        ui.emit(&Event::Finished {
            task: &self.task,
            ok: answers.iter().all(|answer| *answer == Answer::Passed),
            seconds: told.timeline.start.elapsed().as_secs(),
            log: &told.log_path,
            rerun: self.rerun.as_deref(),
        });
        Ok((answers, run))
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
            plan += &format!("{} {}\r\n", test.name, self.number(test));
        }
        Ok(fs::write(job.join("plan.txt"), plan)?)
    }

    pub fn number(&self, test: &Test) -> u64 {
        let own = test.about.cuts.or(test.about.seconds);
        self.number.or(own).unwrap_or(0)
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

    /// One start of Windows until it stops or loses its power, and a check of the disk.
    pub fn windows_and_disk(
        &self,
        project: &Project,
        run: &Path,
        windows: &Script,
        told: &mut Told,
        cut: Option<&mut Cut>,
    ) -> Result<Option<Trouble>> {
        let vm = run.join("vm");
        // Windows is never silent for 10 minutes, on top of the seconds that the tests ask for.
        let limit = env::var("WOB_SILENCE").map(|text| text.parse());
        let silence = Duration::from_secs(limit.unwrap_or(Ok(600))? + self.asked());
        let trouble = told.follow(project, windows, &vm, silence, cut)?;
        let again = || Answer::Failed("FAIL Windows started again".into());
        if let Some(trouble) = trouble.or(told.timeline.restarted.then(again)) {
            return Ok(Some(Trouble::Windows(trouble)));
        }
        let of_btrfs = format!("vms/{}/freeldr.ini", self.vm);
        if !project.lab.join(of_btrfs).is_file() {
            return Ok(None);
        }
        let check = Script::new(
            "disk check",
            project.root.join("tools/lab/check-disk.sh"),
            vec![vm.join("disk.qcow2").to_string_lossy().into_owned()],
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
        Ok(Some(Trouble::Disk(why)))
    }

    /// The seconds that the tests ask for.
    fn asked(&self) -> u64 {
        let seconds = |test: &&Test| self.number.or(test.about.seconds);
        self.tests.iter().filter_map(seconds).sum()
    }
}

/// Trouble of all the tests always leaves a failure behind, and what is unclear never becomes a pass.
fn blame(mut answers: Vec<Answer>, trouble: Option<Trouble>) -> Vec<Answer> {
    let failed = |answer: &Answer| matches!(answer, Answer::Failed(_));
    let silent = matches!(trouble, Some(Trouble::Windows(Answer::Unclear(_))));
    let blamed = |answer| failed(answer) || silent && matches!(answer, Answer::Unclear(_));
    let any_blamed = answers.iter().any(blamed);
    for answer in answers.iter_mut().filter(|answer| !failed(answer)) {
        *answer = match (&trouble, &answer) {
            (Some(Trouble::Disk(why)), _) => Answer::Failed(why.clone()),
            (Some(Trouble::Windows(all)), _) if !any_blamed => all.clone(),
            // Another one stopped Windows, so this one has no result yet.
            (Some(Trouble::Windows(_)), Answer::Passed) => Answer::DidNotRun,
            (None, Answer::DidNotRun) => Answer::Unclear("unclear: it said nothing".into()),
            _ => continue,
        };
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
    pub fn host(&mut self, text: impl Into<String>) -> Result<()> {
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

    /// Reads the serial port until the VM stops, and cuts its power when it is time. Stops the VM itself when Windows says nothing for too long.
    fn follow(
        &mut self,
        project: &Project,
        windows: &Script,
        vm: &Path,
        silence: Duration,
        mut cut: Option<&mut Cut>,
    ) -> Result<Option<Answer>> {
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
            let mut heard = Instant::now();
            loop {
                let done = script.is_finished();
                for line in port.lines()? {
                    heard = Instant::now();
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
                if cut.as_mut().is_some_and(|cut| cut.now()) {
                    self.stop(project, vm)?;
                    self.host(POWER_CUT)?;
                }
                if self.timeline.silent.is_none() && heard.elapsed() > silence {
                    let text = format!(
                        "unclear: Windows said nothing for {} s. A busy computer does that too. \
                         To prove a fix for a freeze, let the test itself Fail after some seconds",
                        silence.as_secs()
                    );
                    self.host(&text)?;
                    self.timeline.silent = Some(text);
                    self.stop(project, vm)?;
                }
                thread::sleep(Duration::from_millis(50));
            }
            script.join().expect("the thread of the VM does not panic")
        })?;
        fs::write(vm.with_file_name("vm.log"), lines.join("\n"))?;
        if let Some(silent) = &self.timeline.silent {
            return Ok(Some(Answer::Unclear(silent.clone())));
        }
        if cut.map_or(ok, |cut| cut.done) {
            return Ok(None);
        }
        let last = lines.last().map_or("it printed nothing", String::as_str);
        let why = format!("FAIL {last}");
        self.host(&why)?;
        Ok(Some(Answer::Failed(why)))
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
