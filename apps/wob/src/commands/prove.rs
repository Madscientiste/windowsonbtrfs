use std::{
    fs::{self, File},
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use anyhow::{Context, Result, anyhow, bail};

use crate::{
    builds::{self, Build},
    cli::ProveArgs,
    commands::test,
    event::Event,
    lanes::{self, Lane},
    project::{Layer, Project, Test},
    source::Source,
    stop,
    ui::{Recorder, Ui},
    verdict::{Outcome, Runs, Verdict, judge},
};

const NTFS_VM: &str = "win11";

/// The Windows that a test runs on: with the old driver, with the new one, or on NTFS.
struct Side {
    name: &'static str,
    build: Option<Build>,
    /// The name of the VM, and the lock that keeps it.
    vm: OnceLock<Result<(String, Option<File>), String>>,
}

enum Step<'a> {
    MakeVm(&'a Side),
    Run { test: usize, side: usize },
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
        ntfs = Side {
            name: "ntfs",
            build: None,
            vm: OnceLock::from(Ok((NTFS_VM.into(), None))),
        };
        all.push(&ntfs);
    }
    for _ in 0..args.times {
        for test in 0..tests.len() {
            steps.extend((0..all.len()).map(|side| Step::Run { test, side }));
        }
    }

    let mut runs = vec![vec![Vec::new(); all.len()]; tests.len()];
    let mut proven = 0;
    let mut error = None;
    let broken = AtomicBool::new(false);
    let work = |step| {
        if broken.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let done = match step {
            Step::MakeVm(side) => make_vm(&copy, side).map(|()| None),
            Step::Run { test, side } => run_test(&copy, &tests[test], all[side], &args.extra)
                .map(|run| Some((test, side, run))),
        };
        broken.fetch_or(done.is_err(), Ordering::SeqCst);
        done
    };
    lanes::each(args.jobs, steps, work, |done| match done {
        Ok(None) => {}
        Ok(Some((test, side, run))) => {
            runs[test][side].push(run);
            if runs[test].iter().all(|side| side.len() == args.times) {
                let verdict = tell(ui, &tests[test].name, &runs[test]);
                proven += usize::from(verdict == Verdict::Proven);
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
    let mut names = args.names.clone();
    names.sort();
    names.dedup();
    if let Some(name) = names
        .iter()
        .find(|name| !tests.iter().any(|test| test.name == **name))
    {
        bail!("there is no test named {name}. `wob test` lists them");
    }
    tests.retain(|test| names.contains(&test.name));
    for test in &tests {
        if test.about.layer == Layer::Speed || !test.uses_vm() {
            bail!("{} can't compare two drivers side by side", test.name);
        }
        test.check_extra(&args.extra)?;
    }
    Ok(tests)
}

fn make_vm(project: &Project, side: &Side) -> Result<()> {
    let build = side.build.as_ref().context("this side has its VM")?;
    let made = build.make_vm(project, &Recorder::default());
    let made = made.map_err(|error| format!("no VM for the {} driver: {error:#}", side.name));
    let result = made
        .as_ref()
        .map(|_| ())
        .map_err(|error| anyhow!("{error}"));
    // The tests wait for this, also when it is an error.
    let _ = side.vm.set(made.map(|lock| (build.vm(), Some(lock))));
    result
}

fn run_test(
    project: &Project,
    test: &Test,
    side: &Side,
    extra: &[String],
) -> Result<(Outcome, String)> {
    let vm = side.vm.wait().as_ref();
    let (vm, _) = vm.map_err(|problem| anyhow!("{problem}"))?;
    let record = Recorder::default();
    let _lane = Lane::wait(project, &record)?;
    let mut script = test::script(project, test, vm, extra);
    script.task += &format!(" {}", side.name);
    let ok = script.run(project, &record)?;
    if stop::requested() {
        bail!("stopped");
    }
    let log = record.log();
    let run = Path::new(&log).file_stem().unwrap_or_default();
    let run = project.lab.join("runs").join(run);
    // Most tests send the output of `tools/lab/vm.sh` there.
    let vm_log = fs::read(run.join("vm.log")).unwrap_or_default();
    let vm_log = String::from_utf8_lossy(&vm_log);
    let outcome = Outcome::read(ok, &record.lines(), &vm_log);
    let told = match &side.build {
        Some(build) => build.check_loaded(&run)?,
        None => true,
    };
    Ok((
        if told {
            outcome
        } else {
            outcome.of_unknown_driver()
        },
        log,
    ))
}

fn tell(ui: &dyn Ui, test: &str, sides: &[Vec<(Outcome, String)>]) -> Verdict {
    let runs = |side: usize| sides.get(side).map_or(&[][..], Vec::as_slice);
    let verdict = judge(runs(0), runs(1), runs(2));
    ui.emit(&Event::Verdict {
        test,
        verdict,
        before: &Runs::sum(runs(0)),
        now: &Runs::sum(runs(1)),
        ntfs: sides.get(2).map(|runs| Runs::sum(runs)).as_ref(),
    });
    verdict
}
