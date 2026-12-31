//! Tests that share power cuts. In each round Windows starts, checks the last cut, writes, and loses its power.

use std::{
    collections::HashSet,
    env, fs,
    path::Path,
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, ensure};

use crate::{
    project::{Project, Test},
    runner::Script,
    shared::{Shared, Told, Trouble},
    timeline::{From, Moment},
};

/// The power goes some seconds after every test wrote its first safe change.
pub struct Cut {
    waiting: HashSet<String>,
    delay: Duration,
    at: Option<Instant>,
    pub done: bool,
}

impl Cut {
    fn new<'a>(tests: impl Iterator<Item = &'a str>) -> Self {
        Self {
            waiting: tests.map(Into::into).collect(),
            delay: delay(),
            at: None,
            done: false,
        }
    }

    pub fn hear(&mut self, moment: &Moment) {
        // A test that fails before it is ready must not keep the others waiting.
        let ready = moment.text == "READY" || moment.text.starts_with("FAIL");
        if moment.from == From::Test && ready {
            self.waiting.remove(&moment.test);
        }
    }

    /// Whether it is time to cut.
    pub fn now(&mut self) -> bool {
        if self.done || !self.waiting.is_empty() {
            return false;
        }
        self.done = Instant::now() >= *self.at.get_or_insert_with(|| Instant::now() + self.delay);
        self.done
    }
}

/// From 3 to 23 seconds.
fn delay() -> Duration {
    // Only for the tests of `wob` itself.
    if env::var_os("WOB_FAST_CUTS").is_some() {
        return Duration::from_millis(100);
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let random = u64::from(now.unwrap_or_default().subsec_micros() % 20_000);
    let more = env::var("WAIT").ok().and_then(|text| text.parse().ok());
    Duration::from_millis(3000 + random) + Duration::from_secs(more.unwrap_or(0))
}

impl Shared<'_> {
    pub fn with_cuts(
        &self,
        project: &Project,
        run: &Path,
        told: &mut Told,
    ) -> Result<Option<Trouble>> {
        let cuts = |test: &Test| self.number(test);
        let last = self.tests.iter().map(|test| cuts(test)).max().unwrap_or(0);
        let (vm, job) = (run.join("vm"), run.join("job"));
        for round in 0..=last {
            // A test with fewer cuts than another one has ended by then.
            let tests = || self.tests.iter().filter(|test| round <= cuts(test));
            let writing = tests().filter(|test| round < cuts(test));
            let mut cut = Cut::new(writing.map(|test| test.name.as_str()));
            let mut plan = String::new();
            for test in tests() {
                let (name, cuts) = (&test.name, cuts(test));
                plan += &format!("{name} {cuts} {round}\r\n");
                let safe = told.timeline.safe(name).join("\r\n");
                fs::write(job.join(name).join("safe.txt"), safe)?;
            }
            fs::write(job.join("plan.txt"), plan)?;
            let windows = if round == 0 {
                self.first_start(project, run)
            } else {
                for file in tests().map(|test| format!("{}/safe.txt", test.name)) {
                    to_windows(&vm, &job, &file)?;
                }
                to_windows(&vm, &job, "plan.txt")?;
                fs::remove_file(vm.join("serial.log"))?;
                let script = project.root.join("tools/lab/vm.sh");
                let vm = vm.to_string_lossy().into_owned();
                Script::new("windows", script, vec!["again".into(), vm])
            };
            told.timeline.new_start();
            let wanted = (round < last).then_some(&mut cut);
            let trouble = self.windows_and_disk(project, run, &windows, told, wanted)?;
            if trouble.is_some() {
                return Ok(trouble);
            }
            for test in tests().filter(|test| round < cuts(test)) {
                after_cut(project, test, run, round, told)?;
            }
        }
        Ok(None)
    }
}

/// Copies a file of the job to the job disk of a VM that is off.
fn to_windows(vm: &Path, job: &Path, file: &str) -> Result<()> {
    let disk = format!("{}@@1M", vm.join("job.img").display());
    let copy = Command::new("mcopy")
        .args(["-o", "-i", &disk])
        .arg(job.join(file))
        .arg(format!("::/job/{file}"))
        .status()?;
    ensure!(copy.success(), "can't copy {file} to the job disk");
    Ok(())
}

/// `after-cut.sh DISK SAFE FOLDER ROUND` of a test looks at the disk from Linux, and answers like the test itself.
fn after_cut(
    project: &Project,
    test: &Test,
    run: &Path,
    round: u64,
    told: &mut Told,
) -> Result<()> {
    let script = test.dir.join("after-cut.sh");
    // Only a btrfs disk was checked.
    if !script.is_file() || !run.join("disk-check.txt").is_file() {
        return Ok(());
    }
    let folder = run.join(&test.name);
    fs::create_dir_all(&folder)?;
    let safe = folder.join("safe.txt");
    fs::write(&safe, told.timeline.safe(&test.name).join("\n") + "\n")?;
    let done = Command::new(&script)
        .arg(run.join("vm/disk.qcow2"))
        .args([&safe, &folder])
        .arg(round.to_string())
        .env("LAB", &project.lab)
        .output()?;
    let said = String::from_utf8_lossy(&done.stdout).into_owned();
    for line in said.lines() {
        told.linux(&test.name, line)?;
    }
    if !done.status.success() && !said.contains("FAIL") {
        let error = String::from_utf8_lossy(&done.stderr);
        let last = error.lines().last().unwrap_or("it printed nothing");
        told.linux(&test.name, &format!("FAIL after-cut.sh stopped: {last}"))?;
    }
    Ok(())
}
