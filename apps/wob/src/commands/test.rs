use std::{
    fs::File,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;

use crate::{
    builds,
    cli::{self, TestArgs},
    event::Event,
    lanes::{self, Lane},
    project::{DEFAULT_VM, Layer, Project, Test},
    runner::Script,
    shared::Shared,
    stop,
    timeline::Answer,
    ui::Ui,
};

/// What a test showed, with a second try after a failure.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Passed,
    /// Not a pass: the test or the driver is not stable.
    SecondTry,
    Failed,
}

pub fn run(project: &Project, ui: &dyn Ui, args: &TestArgs) -> Result<bool> {
    let all = project.tests()?;
    if args.names.is_empty() && args.layer.is_empty() {
        list(ui, &all);
        return Ok(true);
    }
    if args.jobs > 1 && args.layer.contains(&Layer::Speed) {
        bail!("a benchmark runs alone, so leave out --jobs");
    }
    let named = choose(&all, args)?;
    let (vm, _lock) = choose_vm(project, ui, &args.vm, args.mine)?;
    if !named.is_empty() {
        return run_all(project, ui, &named, &vm, args, "");
    }
    let mut layers = args.layer.clone();
    layers.sort();
    layers.dedup();
    let mut ok = true;
    for layer in layers {
        let name = format!("{layer:?}").to_lowercase();
        if !ok && !args.keep_going {
            ui.emit(&Event::Skipped {
                task: &name,
                reason: "a layer before it failed. --keep-going runs it too",
            });
            continue;
        }
        let tests = of_layer(ui, &all, layer);
        ok &= run_all(project, ui, &tests, &vm, args, &format!("{name}: "))?;
    }
    Ok(ok)
}

fn run_all(
    project: &Project,
    ui: &dyn Ui,
    tests: &[&Test],
    vm: &str,
    args: &TestArgs,
    title: &str,
) -> Result<bool> {
    let (mut sharing, alone): (Vec<&Test>, Vec<&Test>) = tests
        .iter()
        .partition(|test| args.together && test.can_share());
    sharing.sort_by_key(|test| test.about.last.is_some());
    let (cut, running): (Vec<_>, Vec<_>) =
        sharing.iter().partition(|test| test.about.cuts.is_some());
    let mut groups: Vec<_> = alone.chunks(1).collect();
    groups.extend(
        [&running[..], &cut[..]]
            .into_iter()
            .filter(|group| !group.is_empty()),
    );
    let shown = if args.jobs > 1 {
        side_by_side(project, ui, &groups, vm, args)?
    } else {
        let run = |group: &&[&Test]| run_group(project, ui, group, vm, args);
        groups.iter().map(run).collect::<Result<Vec<_>>>()?
    };
    Ok(tell(ui, &groups.concat(), &shown.concat(), title))
}

fn choose<'a>(all: &'a [Test], args: &TestArgs) -> Result<Vec<&'a Test>> {
    let mut tests = Vec::new();
    for name in &args.names {
        let Some(test) = all.iter().find(|test| test.name == *name) else {
            bail!("there is no test named {name}. `wob test` lists them");
        };
        test.check_extra(&args.extra)?;
        if args.mine && !test.uses_vm() {
            bail!("{name} takes no VM, so --mine would change nothing");
        }
        tests.push(test);
    }
    if tests.len() > 1 && !args.extra.is_empty() {
        bail!(
            "arguments after -- are for one test, and you named {}",
            tests.len()
        );
    }
    if args.jobs > 1 && tests.iter().any(|test| test.about.layer == Layer::Speed) {
        bail!("a benchmark runs alone, so leave out --jobs");
    }
    Ok(tests)
}

fn of_layer<'a>(ui: &dyn Ui, all: &'a [Test], layer: Layer) -> Vec<&'a Test> {
    let mut tests = Vec::new();
    for test in all.iter().filter(|test| test.about.layer == layer) {
        match &test.about.needs {
            None => tests.push(test),
            Some(needs) => ui.emit(&Event::Skipped {
                task: &test.name,
                reason: &format!("it needs {needs}"),
            }),
        }
    }
    tests
}

/// The VM of the tests, and the lock that keeps it.
pub fn choose_vm(project: &Project, ui: &dyn Ui, vm: &str, mine: bool) -> Result<(String, File)> {
    if mine {
        return builds::mine(project, ui, vm);
    }
    Ok((vm.to_owned(), builds::keep(project, vm)?))
}

fn list(ui: &dyn Ui, tests: &[Test]) {
    for layer in Layer::value_variants() {
        let about = layer.to_possible_value().expect("no layer is hidden");
        let summary = about
            .get_help()
            .map(ToString::to_string)
            .unwrap_or_default();
        ui.emit(&Event::Group {
            name: about.get_name(),
            summary: &summary,
        });
        for test in tests.iter().filter(|test| test.about.layer == *layer) {
            ui.emit(&Event::Item {
                kind: "test",
                name: &test.name,
                summary: &test.about.summary,
            });
        }
    }
}

fn side_by_side(
    project: &Project,
    ui: &dyn Ui,
    groups: &[&[&Test]],
    vm: &str,
    args: &TestArgs,
) -> Result<Vec<Vec<Shown>>> {
    let mut shown = vec![Vec::new(); groups.len()];
    let mut error = None;
    let broken = AtomicBool::new(false);
    let work = |(index, group): (usize, &&[&Test])| {
        if broken.load(Ordering::SeqCst) {
            return None;
        }
        let done = run_group(project, ui, group, vm, args);
        broken.fetch_or(done.is_err(), Ordering::SeqCst);
        Some((index, done))
    };
    let items = groups.iter().enumerate().collect();
    lanes::each(args.jobs, items, work, |done| {
        let Some((index, done)) = done else {
            return;
        };
        match done {
            Ok(result) => shown[index] = result,
            Err(problem) => error = error.take().or(Some(problem)),
        }
    });
    error.map_or(Ok(shown), Err)
}

/// Returns whether every test passed at its first try.
fn tell(ui: &dyn Ui, tests: &[&Test], shown: &[Shown], title: &str) -> bool {
    let names = |wanted: Shown| -> Vec<&str> {
        let pairs = tests.iter().zip(shown);
        let pairs = pairs.filter(|(_, shown)| **shown == wanted);
        pairs.map(|(test, _)| test.name.as_str()).collect()
    };
    let mut message = format!("{title}{} passed", names(Shown::Passed).len());
    for (what, names) in [
        ("failed", names(Shown::Failed)),
        ("passed only at the second try", names(Shown::SecondTry)),
    ] {
        if !names.is_empty() {
            message += &format!(", {} {what}: {}", names.len(), names.join(", "));
        }
    }
    let ok = shown.iter().all(|shown| *shown == Shown::Passed);
    if !title.is_empty() || tests.len() > 1 || shown.contains(&Shown::SecondTry) {
        ui.emit(&Event::Summary {
            ok,
            message: &message,
        });
    }
    ok
}

/// Several tests share one Windows. One that did not pass there runs again alone, so that no other test can be to blame.
fn run_group(
    project: &Project,
    ui: &dyn Ui,
    group: &[&Test],
    vm: &str,
    args: &TestArgs,
) -> Result<Vec<Shown>> {
    if let [test] = group {
        return Ok(vec![run_one(project, ui, test, vm, args)?]);
    }
    project.check_vm(vm)?;
    let together = Shared {
        task: "tests together".into(),
        tests: group.to_vec(),
        vm: vm.into(),
        number: None,
        seed: seed(args.seed),
        rerun: Some(rerun_command(group, args)),
    };
    let found = {
        let _lane = Lane::wait(project, ui, 1)?;
        together.run(project, ui)?
    };
    let alone = |(test, answer): (&&Test, Answer)| {
        if stop::requested() {
            bail!("stopped");
        }
        match answer {
            Answer::Passed => Ok(Shown::Passed),
            // It has no result yet, so this is its first try.
            Answer::DidNotRun | Answer::Unclear(_) => run_one(project, ui, test, vm, args),
            Answer::Failed(_) if args.once => Ok(Shown::Failed),
            Answer::Failed(_) => {
                let task = format!("test {} alone", test.name);
                let _lane = Lane::wait(project, ui, 1)?;
                let run = Alone {
                    task,
                    vm,
                    extra: &args.extra,
                    seed: together.seed,
                    rerun: Some(rerun_command(&[test], args)),
                };
                match start(project, ui, test, run)?.0 {
                    true => Ok(Shown::SecondTry),
                    false => Ok(Shown::Failed),
                }
            }
        }
    };
    let failed = |answer: &Answer| matches!(answer, Answer::Failed(_));
    let failed: Vec<_> = found.answers.iter().map(failed).collect();
    let shown: Vec<_> = group
        .iter()
        .zip(found.answers)
        .map(alone)
        .collect::<Result<_>>()?;
    let only_together = |(failed, shown): (&bool, &Shown)| *failed && *shown == Shown::SecondTry;
    if failed.iter().zip(&shown).any(only_together) {
        let run = found.run.file_name().unwrap_or_default().to_string_lossy();
        let line = format!("Failed only beside other tests. Find out which: wob replay {run}");
        ui.emit(&Event::Result { text: &line });
    }
    Ok(shown)
}

fn run_one(
    project: &Project,
    ui: &dyn Ui,
    test: &Test,
    vm: &str,
    args: &TestArgs,
) -> Result<Shown> {
    if test.uses_vm() {
        project.check_vm(vm)?;
    }
    let seed = seed(args.seed);
    let try_it = |task: String| {
        // The quick tests start no VM.
        let _lane = match test.about.layer {
            Layer::Quick => None,
            _ => Some(Lane::wait(project, ui, test.about.vms)?),
        };
        let run = Alone {
            task,
            vm,
            extra: &args.extra,
            seed,
            rerun: Some(rerun_command(&[test], args)),
        };
        let (ok, _) = start(project, ui, test, run)?;
        if stop::requested() {
            bail!("stopped");
        }
        Ok(ok)
    };
    let task = format!("test {}", test.name);
    if try_it(task.clone())? {
        return Ok(Shown::Passed);
    }
    if args.once {
        return Ok(Shown::Failed);
    }
    Ok(if try_it(format!("{task} again"))? {
        Shown::SecondTry
    } else {
        Shown::Failed
    })
}

/// The given number, or another one each time.
pub fn seed(given: Option<u32>) -> u32 {
    given.unwrap_or_else(|| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.unwrap_or_default().subsec_nanos() % 100_000
    })
}

/// One run of one test.
pub struct Alone<'a> {
    pub task: String,
    pub vm: &'a str,
    pub extra: &'a [String],
    pub seed: u32,
    /// What the user types to run it again.
    pub rerun: Option<String>,
}

/// Runs one test alone, whatever its shape. Returns whether it passed, and the folder of the run.
pub fn start(project: &Project, ui: &dyn Ui, test: &Test, run: Alone) -> Result<(bool, PathBuf)> {
    if test.can_share() {
        let number = run.extra.first().map(|word| word.parse());
        let alone = Shared {
            task: run.task,
            tests: vec![test],
            vm: run.vm.into(),
            number: number
                .transpose()
                .context("after -- goes a number of seconds, or of power cuts")?,
            seed: run.seed,
            rerun: run.rerun,
        };
        let found = alone.run(project, ui)?;
        return Ok((found.answers == [Answer::Passed], found.run));
    }
    let mut script = script(project, test, run.vm, run.extra)?;
    script.task = run.task;
    script.rerun = run.rerun;
    script.show_output = test.about.layer == Layer::Speed;
    script.run_in(project, ui)
}

fn rerun_command(tests: &[&Test], args: &TestArgs) -> String {
    let mut sub = vec!["test"];
    sub.extend(tests.iter().map(|test| test.name.as_str()));
    if tests.len() > 1 {
        sub.push("--together");
    }
    let seed = args.seed.map(|seed| seed.to_string());
    if let Some(seed) = &seed {
        sub.extend(["--seed", seed]);
    }
    if args.vm != DEFAULT_VM {
        sub.extend(["--vm", args.vm.as_str()]);
    }
    if args.mine {
        sub.push("--mine");
    }
    cli::rerun(&sub, &args.extra, false)
}

fn script(project: &Project, test: &Test, vm: &str, extra: &[String]) -> Result<Script> {
    let (script, mut args) = match test.own_script() {
        Some(script) => (script, fill_in(&test.about.args, vm)),
        None => {
            let job = test.dir.join("job").to_string_lossy().into_owned();
            (
                project.root.join("tools/lab/vm.sh"),
                vec!["run".into(), vm.into(), job],
            )
        }
    };
    args.extend_from_slice(extra);
    let mut script = Script::new(format!("test {}", test.name), script, args);
    if test.own_script().is_none() {
        // Those checks are about btrfs.
        let on_btrfs = project
            .lab
            .join("vms")
            .join(vm)
            .join("freeldr.ini")
            .is_file();
        let known = if on_btrfs {
            test.known(&project.root)?
        } else {
            Vec::new()
        };
        script.only_job = Some(known);
    }
    Ok(script)
}

fn fill_in(args: &[String], vm: &str) -> Vec<String> {
    args.iter().map(|arg| arg.replace("{vm}", vm)).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_vm_goes_in_its_place() {
        let args = ["3".to_owned(), "win11".to_owned(), "{vm}".to_owned()];
        assert_eq!(super::fill_in(&args, "mine"), ["3", "win11", "mine"]);
    }
}
