use std::{
    fs::{self, File},
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use anyhow::{Context, Result, bail};

use crate::{
    builds::{self, Build},
    cli::{self, ProveArgs},
    commands::test::{self, Alone},
    event::Event,
    lanes::{self, Lane},
    project::{Layer, Project, Test},
    shared::Shared,
    source::Source,
    stop,
    timeline::Answer,
    ui::{Recorder, Ui},
    verdict::{Outcome, Report, Run, Verdict},
};

const NTFS_VM: &str = "win11";

/// The Windows that a test runs on: with the old driver, with the new one, or on NTFS.
struct Side {
    name: &'static str,
    build: Option<Build>,
    /// The name of the VM, and the lock that keeps it.
    vm: OnceLock<Result<(String, File), String>>,
}

impl Side {
    /// Waits until the VM is made.
    fn vm(&self) -> Result<&str> {
        match self.vm.wait() {
            Ok((vm, _)) => Ok(vm),
            Err(problem) => bail!("{problem}"),
        }
    }

    /// Whether Windows said which driver it had loaded in this run. Another one than ours is an error.
    fn knows_driver(&self, run: &Path) -> Result<bool> {
        let build = self.build.as_ref();
        build.map_or(Ok(true), |build| build.check_loaded(run))
    }
}

enum Step<'a> {
    MakeVm(&'a Side),
    /// More than one test share a Windows.
    Run {
        tests: Vec<usize>,
        side: usize,
    },
}

pub fn run(project: &Project, ui: &dyn Ui, args: &ProveArgs) -> Result<bool> {
    let started = Instant::now();
    let root = &project.root;
    let now = Source::now(root)?;
    let before = match &args.before {
        Some(commit) => Source::commit(root, commit)?,
        None => Source::before(root)?,
    };
    let same = |path| Ok::<_, anyhow::Error>(before.id(root, path)? == now.id(root, path)?);
    if same("system/driver")? && same("system/bootloader")? {
        let name = &before.name;
        bail!("your driver and boot loader are those of {name}, so there is nothing to prove");
    }

    // The tests come from a copy, so you can go on editing while they run.
    let files = tempfile::tempdir()?;
    now.export(root, files.path())?;
    let copy = Project {
        root: files.path().to_owned(),
        lab: project.lab.clone(),
    };
    let tests = choose(&copy, args)?;
    project.check_vm(&args.vm)?;
    let _base = builds::keep(project, &args.vm)?;
    builds::forget_old(project)?;
    let mut sides = Vec::new();
    for (name, source) in [("old", &before), ("new", &now)] {
        let build = Build::of(project, source, &now, &args.vm)?;
        ui.emit(&Event::Item {
            kind: "driver",
            name: &format!("{name} driver"),
            summary: &format!("from {}, in {}", source.name, build.vm()),
        });
        let (build, vm) = (Some(build), OnceLock::new());
        sides.push(Side { name, build, vm });
    }
    let mut steps: Vec<_> = sides.iter().map(Step::MakeVm).collect();
    let ntfs;
    let mut all: Vec<_> = sides.iter().collect();
    if args.ntfs {
        project.check_vm(NTFS_VM)?;
        let lock = builds::keep(project, NTFS_VM)?;
        ntfs = Side {
            name: "ntfs",
            build: None,
            vm: OnceLock::from(Ok((NTFS_VM.into(), lock))),
        };
        all.push(&ntfs);
    }
    let (sharing, alone): (Vec<_>, Vec<_>) =
        (0..tests.len()).partition(|test| args.together && tests[*test].can_share());
    let mut groups: Vec<_> = alone.chunks(1).collect();
    let (cut, running): (Vec<_>, Vec<_>) = sharing
        .iter()
        .partition(|test| tests[**test].about.cuts.is_some());
    let shared = [&running[..], &cut[..]].into_iter();
    groups.extend(shared.filter(|group| !group.is_empty()));
    for _ in 0..args.times {
        for group in &groups {
            let run = |side| Step::Run {
                tests: group.to_vec(),
                side,
            };
            steps.extend((0..all.len()).map(run));
        }
    }

    let mut runs = vec![vec![Vec::new(); all.len()]; tests.len()];
    let mut proven = 0;
    let mut error = None;
    let broken = AtomicBool::new(false);
    let work = |step| do_step(&copy, ui, &tests, &all, &args.extra, &broken, step);
    lanes::each(args.jobs, steps, work, |done| match done {
        Ok(done) => {
            for (test, side, run) in done {
                runs[test][side].push(run);
                if runs[test].iter().all(|side| side.len() == args.times) {
                    let mut report = Report::new(&tests[test].name, &runs[test]);
                    report.rerun = Some(cli::rerun_prove(&tests[test].name, args));
                    ui.emit(&Event::Verdict(&report));
                    proven += usize::from(report.verdict == Verdict::Proven);
                }
            }
        }
        Err(problem) => error = error.take().or(Some(problem)),
    });
    if let Some(error) = error {
        return Err(error);
    }
    let (count, seconds) = (tests.len(), started.elapsed().as_secs());
    ui.emit(&Event::Summary {
        ok: proven == count,
        message: &format!("{proven} of {count} proven in {seconds}s"),
    });
    Ok(proven == count)
}

/// Finds the tests, and refuses one that can't tell two drivers apart.
fn choose(project: &Project, args: &ProveArgs) -> Result<Vec<Test>> {
    let mut tests = project.tests()?;
    let known = |name: &&String| tests.iter().any(|test| test.name == **name);
    if let Some(name) = args.names.iter().find(|name| !known(name)) {
        bail!("there is no test named {name}. `wob test` lists them");
    }
    tests.retain(|test| args.names.contains(&test.name));
    // The order of `wob test`: as named, and `last` after the others.
    let place = |test: &Test| args.names.iter().position(|name| *name == test.name);
    tests.sort_by_key(|test| (test.about.last.is_some(), place(test)));
    for test in &tests {
        if test.about.layer == Layer::Speed || !test.uses_vm() {
            bail!("{} can't compare two drivers side by side", test.name);
        }
        test.check_extra(&args.extra)?;
    }
    Ok(tests)
}

/// Does nothing more once `broken` is set, and sets it when the step fails.
fn do_step(
    project: &Project,
    ui: &dyn Ui,
    tests: &[Test],
    sides: &[&Side],
    extra: &[String],
    broken: &AtomicBool,
    step: Step,
) -> Result<Vec<(usize, usize, Run)>> {
    if broken.load(Ordering::SeqCst) {
        if let Step::MakeVm(side) = step {
            // A run may wait for this VM already.
            let _ = side.vm.set(Err("another step failed first".into()));
        }
        return Ok(Vec::new());
    }
    let done = match step {
        Step::MakeVm(side) => make_vm(project, ui, side).map(|()| Vec::new()),
        Step::Run { tests: group, side } => {
            let chosen: Vec<_> = group.iter().map(|test| &tests[*test]).collect();
            let runs = match chosen[..] {
                [test] => run_test(project, ui, test, sides[side], extra).map(|run| vec![run]),
                _ => run_group(project, ui, chosen, sides[side], extra),
            };
            let pairs = |runs| group.into_iter().zip(runs);
            runs.map(|runs| pairs(runs).map(|(test, run)| (test, side, run)).collect())
        }
    };
    broken.fetch_or(done.is_err(), Ordering::SeqCst);
    done
}

fn make_vm(project: &Project, ui: &dyn Ui, side: &Side) -> Result<()> {
    let build = side.build.as_ref().context("this side has its VM")?;
    let made = build.make_vm(project, &Recorder::beside(ui));
    let made = made.map_err(|error| format!("no VM for the {} driver: {error:#}", side.name));
    // The tests wait for this, also when it is an error.
    let _ = side.vm.set(made.map(|lock| (build.vm(), lock)));
    side.vm().map(|_| ())
}

/// A test that did not pass in the shared Windows runs again alone, and that result counts.
fn run_group(
    project: &Project,
    ui: &dyn Ui,
    tests: Vec<&Test>,
    side: &Side,
    extra: &[String],
) -> Result<Vec<Run>> {
    let vm = side.vm()?;
    let record = Recorder::default();
    let together = Shared {
        task: format!("tests together {}", side.name),
        tests,
        vm: vm.into(),
        number: None,
        rerun: None,
    };
    let (answers, run) = {
        let _lane = Lane::wait(project, ui, 1)?;
        together.run(project, &record)?
    };
    if stop::requested() {
        bail!("stopped");
    }
    let known = side.knows_driver(&run)?;
    let pairs = together.tests.iter().zip(answers);
    let judge = |(test, answer): (&&Test, Answer)| {
        if known && answer == Answer::Passed {
            return Ok((Outcome::Passed, record.log()));
        }
        let (outcome, log) = run_test(project, ui, test, side, extra)?;
        Ok(match (answer, outcome) {
            (Answer::Failed(why) | Answer::Unclear(why), Outcome::Passed) => {
                let why = format!("it only fails beside other tests: {why}");
                (Outcome::Unclear(why), record.log())
            }
            (_, outcome) => (outcome, log),
        })
    };
    pairs.map(judge).collect()
}

fn run_test(
    project: &Project,
    ui: &dyn Ui,
    test: &Test,
    side: &Side,
    extra: &[String],
) -> Result<Run> {
    let vm = side.vm()?;
    let record = Recorder::default();
    let _lane = Lane::wait(project, ui, test.about.vms)?;
    let alone = Alone {
        task: format!("test {} {}", test.name, side.name),
        vm,
        extra,
        rerun: None,
    };
    let (answer, run) = test::start(project, &record, test, alone)?;
    if stop::requested() {
        bail!("stopped");
    }
    let log = record.log();
    // Most tests send the output of `tools/lab/vm.sh` there.
    let vm_log = read_text(&run.join("vm.log")).unwrap_or_default();
    let mut files = Vec::new();
    let ok = answer == Answer::Passed;
    if !ok && run.is_dir() {
        read_files(&run, &mut files)?;
    }
    let outcome = match (answer, Outcome::read(ok, &record.lines(), &vm_log, &files)) {
        (Answer::Unclear(why), _) => Outcome::Unclear(why),
        (Answer::Failed(why), Outcome::Failed(_)) if test.can_share() => Outcome::Failed(why),
        (_, read) => read,
    };
    let known = side.knows_driver(&run)?;
    Ok((
        if known {
            outcome
        } else {
            outcome.of_unknown_driver()
        },
        log,
    ))
}

/// The text of every `.txt` and `.log` file in `dir`, and in the folders below it.
fn read_files(dir: &Path, files: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let end = path.extension().unwrap_or_default();
        if path.is_dir() && !path.is_symlink() {
            read_files(&path, files)?;
        } else if end == "txt" || end == "log" {
            files.push(read_text(&path)?);
        }
    }
    Ok(())
}

/// Some files of Windows have two bytes for each letter.
fn read_text(path: &Path) -> Result<String> {
    Ok(String::from_utf8_lossy(&fs::read(path)?).replace('\0', ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_waits_for_a_vm_that_is_skipped() {
        let (root, lab) = Default::default();
        let project = Project { root, lab };
        let side = Side {
            name: "new",
            build: None,
            vm: OnceLock::new(),
        };
        let broken = AtomicBool::new(true);
        let step = Step::MakeVm(&side);
        let record = Recorder::default();
        let done = do_step(&project, &record, &[], &[], &[], &broken, step);
        assert!(done.unwrap().is_empty());
        assert!(side.vm.get().is_some_and(Result::is_err));
    }
}
