use std::{
    collections::BTreeSet,
    fs::File,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;

use crate::{
    builds,
    cli::{self, TestArgs},
    covers::Covers,
    event::Event,
    lanes::{self, Lane},
    project::{DEFAULT_VM, Layer, Project, Test},
    runner::Script,
    shared::Shared,
    silence,
    source::Source,
    stop,
    timeline::Answer,
    ui::Ui,
};

/// What a test showed, with a second try after a run without a result.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Passed,
    /// Not a pass: the test or the driver is not stable.
    SecondTry,
    Failed,
    NoResult,
}

impl Shown {
    fn of(answer: &Answer) -> Self {
        match answer {
            Answer::Passed => Self::Passed,
            Answer::Failed(_) => Self::Failed,
            Answer::Unclear(_) | Answer::DidNotRun => Self::NoResult,
        }
    }
}

pub fn run(project: &Project, ui: &dyn Ui, args: &TestArgs) -> Result<bool> {
    let mut all = project.tests()?;
    if args.names.is_empty() && args.layer.is_empty() && !args.changed {
        list(ui, &all);
        return Ok(true);
    }
    if args.jobs > Some(1) && args.layer.contains(&Layer::Speed) {
        bail!("a benchmark runs alone, so leave out --jobs");
    }
    let mut layers = args.layer.clone();
    let mut args = args.clone();
    if args.changed {
        let needs_none = changed(project, ui, &mut all, &args)?;
        if args.dry_run || all.is_empty() {
            list(ui, &all);
            return Ok(args.dry_run || needs_none);
        }
        layers = all.iter().map(|test| test.about.layer).collect();
        args.mine |= all.iter().any(Test::uses_vm);
    }
    let named = choose(&all, &args)?;
    let (vm, _lock) = choose_vm(project, ui, &args)?;
    if !named.is_empty() {
        return run_all(project, ui, &named, &vm, &args, "");
    }
    layers.sort();
    layers.dedup();
    let mut ok = true;
    let several = layers.len() > 1;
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
        ok &= run_all(project, ui, &tests, &vm, &args, &format!("{name}: "))?;
    }
    if several {
        let message = ["not all layers passed", "all layers passed"][usize::from(ok)];
        ui.emit(&Event::Summary { ok, message });
    }
    Ok(ok)
}

/// The tests that the changes can break. It says for each file which ones and why, and which tests it leaves out.
/// Returns whether the changes need no test.
fn changed(project: &Project, ui: &dyn Ui, all: &mut Vec<Test>, args: &TestArgs) -> Result<bool> {
    let covers = Covers::read(project)?;
    let old = Source::before(&project.root)?;
    let files = Source::now(&project.root)?.changed_since(&project.root, &old)?;
    ui.emit(&Event::Group {
        name: "changed",
        summary: &format!("files since {}, and the tests they need", old.name),
    });
    let mut picked = BTreeSet::new();
    for file in &files {
        let pick = covers.pick(file, all)?;
        ui.emit(&Event::Item {
            kind: "file",
            name: file,
            summary: &pick.why,
        });
        picked.extend(pick.tests);
    }
    let mut tests = Vec::new();
    let mut skipped = 0;
    for test in all.drain(..).filter(|test| picked.contains(&test.name)) {
        let needs = test.about.needs.as_ref();
        let needs = needs.map(|needs| format!("it needs {needs}"));
        let reason = if let Some(needs) = &needs {
            needs
        } else if test.about.layer == Layer::Speed {
            "a benchmark runs alone. Run it by its name"
        } else if !args.layer.is_empty() && !args.layer.contains(&test.about.layer) {
            "its layer is not in --layer"
        } else {
            tests.push(test);
            continue;
        };
        skipped += 1;
        ui.emit(&Event::Skipped {
            task: &test.name,
            reason,
        });
    }
    let needs_none = !files.is_empty() && picked.is_empty();
    if tests.is_empty() {
        let message = match skipped {
            0 if needs_none => "these changes need no test".into(),
            0 => "nothing changed, so no test ran".into(),
            1 => "nothing ran, 1 test skipped".into(),
            _ => format!("nothing ran, {skipped} tests skipped"),
        };
        ui.emit(&Event::Summary {
            ok: args.dry_run || needs_none,
            message: &message,
        });
    }
    *all = tests;
    Ok(needs_none)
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
    let mut groups: Vec<_> = alone.chunks(1).collect();
    groups.extend((!sharing.is_empty()).then_some(&sharing[..]));
    // Each quick test works in a folder of its own, so they can't disturb each other.
    let quick = tests.iter().all(|test| test.about.layer == Layer::Quick);
    let jobs = args.jobs.unwrap_or(if quick { 3 } else { 1 });
    let shown = if jobs > 1 {
        side_by_side(project, ui, &groups, vm, args, jobs)?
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
    if args.jobs > Some(1) && tests.iter().any(|test| test.about.layer == Layer::Speed) {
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
fn choose_vm(project: &Project, ui: &dyn Ui, args: &TestArgs) -> Result<(String, File)> {
    if args.mine {
        return builds::mine(project, ui, &args.vm);
    }
    Ok((args.vm.clone(), builds::keep(project, &args.vm)?))
}

fn list(ui: &dyn Ui, tests: &[Test]) {
    for layer in Layer::value_variants() {
        let of_it = |test: &&Test| test.about.layer == *layer;
        let mut tests = tests.iter().filter(of_it).peekable();
        if tests.peek().is_none() {
            continue;
        }
        let about = layer.to_possible_value().expect("no layer is hidden");
        let summary = about
            .get_help()
            .map(ToString::to_string)
            .unwrap_or_default();
        ui.emit(&Event::Group {
            name: about.get_name(),
            summary: &summary,
        });
        for test in tests {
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
    jobs: usize,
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
    lanes::each(jobs, items, work, |done| {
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

/// Returns whether there were tests, and every one passed at its first try.
fn tell(ui: &dyn Ui, tests: &[&Test], shown: &[Shown], title: &str) -> bool {
    let names = |wanted: Shown| -> Vec<&str> {
        let pairs = tests.iter().zip(shown);
        let pairs = pairs.filter(|(_, shown)| **shown == wanted);
        pairs.map(|(test, _)| test.name.as_str()).collect()
    };
    let mut message = format!("{title}{} passed", names(Shown::Passed).len());
    for (what, names) in [
        ("failed", names(Shown::Failed)),
        ("without a result", names(Shown::NoResult)),
        ("passed only at the second try", names(Shown::SecondTry)),
    ] {
        if !names.is_empty() {
            message += &format!(", {} {what}: {}", names.len(), names.join(", "));
        }
    }
    if shown.is_empty() {
        message = format!("{title}no test ran");
    }
    let ok = !shown.is_empty() && shown.iter().all(|shown| *shown == Shown::Passed);
    ui.emit(&Event::Summary {
        ok,
        message: &message,
    });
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
        seconds: None,
        rerun: Some(rerun_command(group, args)),
    };
    let answers = {
        let _lane = Lane::wait(project, ui, 1)?;
        together.run(project, ui)?.0
    };
    let alone = |(test, answer): (&&Test, Answer)| {
        if stop::requested() {
            bail!("stopped");
        }
        match answer {
            Answer::Passed => Ok(Shown::Passed),
            // It has no result yet, so this is its first try.
            Answer::DidNotRun => run_one(project, ui, test, vm, args),
            _ if args.once => Ok(Shown::of(&answer)),
            _ => {
                let task = format!("test {} alone", test.name);
                let _lane = Lane::wait(project, ui, 1)?;
                let run = Alone {
                    task,
                    vm,
                    extra: &args.extra,
                    rerun: Some(rerun_command(&[test], args)),
                };
                Ok(match Shown::of(&start(project, ui, test, run)?.0) {
                    Shown::Passed => Shown::SecondTry,
                    shown => shown,
                })
            }
        }
    };
    group.iter().zip(answers).map(alone).collect()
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
            rerun: Some(rerun_command(&[test], args)),
        };
        let (answer, _) = start(project, ui, test, run)?;
        if stop::requested() {
            bail!("stopped");
        }
        Ok::<_, anyhow::Error>(Shown::of(&answer))
    };
    let first = try_it(format!("test {}", test.name))?;
    if first != Shown::NoResult || args.once {
        return Ok(first);
    }
    Ok(match try_it(format!("test {} again", test.name))? {
        Shown::Passed => Shown::SecondTry,
        shown => shown,
    })
}

/// One run of one test.
pub struct Alone<'a> {
    pub task: String,
    pub vm: &'a str,
    pub extra: &'a [String],
    pub rerun: Option<String>,
}

/// Runs one test alone, whatever its shape. Returns its answer, and the folder of the run.
pub fn start(project: &Project, ui: &dyn Ui, test: &Test, run: Alone) -> Result<(Answer, PathBuf)> {
    if test.can_share() {
        let seconds = run.extra.first().map(|word| word.parse());
        let alone = Shared {
            task: run.task,
            tests: vec![test],
            vm: run.vm.into(),
            seconds: seconds
                .transpose()
                .context("after -- goes a number of seconds")?,
            rerun: run.rerun,
        };
        let (mut answers, run) = alone.run(project, ui)?;
        return Ok((answers.remove(0), run));
    }
    let mut script = script(project, test, run.vm, run.extra)?;
    script.task = run.task;
    script.rerun = run.rerun;
    script.show_output = test.about.layer == Layer::Speed;
    script.quick = test.about.layer == Layer::Quick;
    script.quiet = Some(silence::limit(test.about.seconds.unwrap_or(0))?);
    script.run_in(project, ui)
}

fn rerun_command(tests: &[&Test], args: &TestArgs) -> String {
    let mut sub = vec!["test"];
    sub.extend(tests.iter().map(|test| test.name.as_str()));
    if tests.len() > 1 {
        sub.push("--together");
    }
    if args.vm != DEFAULT_VM {
        sub.extend(["--vm", args.vm.as_str()]);
    }
    if args.mine && tests.iter().any(|test| test.uses_vm()) {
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
