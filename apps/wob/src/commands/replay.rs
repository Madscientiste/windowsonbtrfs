//! Repeats a failed run, then makes it smaller until only the tests are left that it needs to fail.

use std::{fs, path::PathBuf};

use anyhow::{Context, Result, bail};

use crate::{
    cli::ReplayArgs,
    commands::test,
    event::Event,
    lanes::Lane,
    project::{Project, Test},
    shared::Shared,
    stop,
    timeline::{self, Answer, Moment, Plan},
    ui::Ui,
};

pub fn run(project: &Project, ui: &dyn Ui, args: &ReplayArgs) -> Result<bool> {
    let (plan, failed) = read(&find(project, &args.run)?)?;
    let vm = args.vm.as_ref().unwrap_or(&plan.vm);
    let (vm, _lock) = test::choose_vm(project, ui, vm, args.mine)?;
    project.check_vm(&vm)?;

    let mut all = project.tests()?;
    all.retain(|test| test.can_share());
    let mut tests = Vec::new();
    for (name, number) in &plan.tests {
        let index = all.iter().position(|test| test.name == *name);
        let mut test =
            all.swap_remove(index.with_context(|| format!("there is no test {name} now"))?);
        let about = &mut test.about;
        match about.cuts {
            Some(_) => about.cuts = Some(*number),
            None => about.seconds = Some(*number),
        }
        tests.push(test);
    }
    let again = |group: &[&Test], task: &str| -> Result<bool> {
        for _ in 0..args.times {
            let shared = Shared {
                task: task.into(),
                tests: group.to_vec(),
                vm: vm.clone(),
                number: None,
                seed: plan.seed,
                rerun: None,
            };
            let _lane = Lane::wait(project, ui, 1)?;
            let answers = shared.run(project, ui)?.answers;
            if stop::requested() {
                bail!("stopped");
            }
            // Another failure than the one of the run does not count, when that one is known.
            let mut pairs = group.iter().zip(answers);
            if pairs.any(|(test, answer)| {
                matches!(answer, Answer::Failed(_))
                    && (failed.is_empty() || failed.contains(&test.name))
            }) {
                return Ok(true);
            }
        }
        Ok(false)
    };

    let group: Vec<_> = tests.iter().collect();
    let found = smallest(&group, &failed, again)?;
    let names = |group: &[&Test]| {
        let names: Vec<_> = group.iter().map(|test| test.name.as_str()).collect();
        names.join(", ")
    };
    let message = match found.as_deref() {
        None => format!(
            "nothing failed again in {} tries of each run. The timeline is still there",
            args.times
        ),
        Some([test]) => format!("{} fails alone, so the bug is there", test.name),
        Some(group) => format!("the smallest group that still fails: {}", names(group)),
    };
    ui.emit(&Event::Summary {
        ok: found.is_some(),
        message: &message,
    });
    Ok(found.is_some())
}

/// The folder of the run. A part of its name is enough.
fn find(project: &Project, run: &str) -> Result<PathBuf> {
    let direct = PathBuf::from(run);
    if direct.join("timeline.jsonl").is_file() {
        return Ok(direct);
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(project.lab.join("runs"))? {
        let dir = entry?.path();
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        if name.contains(run) && dir.join("timeline.jsonl").is_file() {
            found.push(dir);
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => bail!("no run in .lab/runs has a timeline and {run} in its name"),
        count => bail!("{count} runs have {run} in their name, so give more of it"),
    }
}

/// What the run did, and which of its tests failed. That list is empty when only the disk check failed.
fn read(run: &std::path::Path) -> Result<(Plan, Vec<String>)> {
    let text = fs::read_to_string(run.join("timeline.jsonl"))?;
    let moments: Vec<Moment> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .context("this timeline can't be read")?;
    let plan = moments.first().and_then(|moment| moment.plan.clone());
    let plan = plan.context("this timeline does not start with a plan")?;
    let names = plan.tests.iter().map(|test| test.0.clone());
    let failed =
        names.filter(|name| matches!(timeline::answer(&moments, name, false), Answer::Failed(_)));
    let failed: Vec<_> = failed.collect();
    if failed.is_empty() && !moments.iter().any(|moment| moment.text.starts_with("FAIL")) {
        bail!("nothing failed in {}", run.display());
    }
    Ok((plan, failed))
}

/// Each suspect alone, then all of them, then smaller and smaller groups. The order never changes.
/// `None` when nothing fails again.
fn smallest<'a>(
    all: &[&'a Test],
    failed: &[String],
    fails: impl Fn(&[&'a Test], &str) -> Result<bool>,
) -> Result<Option<Vec<&'a Test>>> {
    let suspect = |test: &&&Test| failed.is_empty() || failed.contains(&test.name);
    for test in all.iter().filter(suspect) {
        if fails(&[test], &format!("{} alone", test.name))? {
            return Ok(Some(vec![test]));
        }
    }
    if all.len() < 2 || !fails(all, "all of them")? {
        return Ok(None);
    }
    let mut group = all.to_vec();
    let mut size = group.len().div_ceil(2);
    loop {
        // Leaves out one piece at a time. What still fails without it, goes on without it.
        let mut at = 0;
        while at < group.len() && group.len() > 1 {
            let end = (at + size).min(group.len());
            let less = [&group[..at], &group[end..]].concat();
            let useful =
                less.len() > 1 && (failed.is_empty() || less.iter().any(|test| suspect(&test)));
            if useful && fails(&less, &format!("{} tests of them", less.len()))? {
                group = less;
            } else {
                at = end;
            }
        }
        if size == 1 {
            return Ok(Some(group));
        }
        size = size.div_ceil(2);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::project::{Layer, TestFile};

    fn tests(names: &str) -> Vec<Test> {
        let test = |name: char| Test {
            name: name.into(),
            dir: PathBuf::new(),
            about: TestFile {
                summary: String::new(),
                layer: Layer::Features,
                args: Vec::new(),
                seconds: None,
                cuts: None,
                last: None,
                known: Vec::new(),
                vms: 1,
                needs: None,
            },
        };
        names.chars().map(test).collect()
    }

    /// Finds the smallest group of "abcdefgh", when a group fails as soon as it holds all of `needs`.
    fn search(needs: &str, failed: &[&str]) -> (Option<String>, usize) {
        let all = tests("abcdefgh");
        let group: Vec<_> = all.iter().collect();
        let failed: Vec<_> = failed.iter().map(|name| name.to_string()).collect();
        let runs = Cell::new(0);
        let found = smallest(&group, &failed, |group, _| {
            runs.set(runs.get() + 1);
            let has = |name: char| group.iter().any(|test| test.name == name.to_string());
            Ok(needs.chars().all(has))
        });
        let names = |group: Vec<&Test>| group.iter().map(|test| test.name.as_str()).collect();
        (found.unwrap().map(names), runs.get())
    }

    #[test]
    fn the_smallest_group_is_found() {
        assert_eq!(search("c", &["c"]), (Some("c".into()), 1));
        assert_eq!(search("c", &[]).0, Some("c".into()));
        for needs in ["bg", "ab", "gh", "ace"] {
            assert_eq!(search(needs, &[&needs[..1]]).0, Some(needs.into()));
            assert_eq!(search(needs, &[]).0, Some(needs.into()));
        }
        assert!(search("bg", &["g"]).1 < 12);
    }

    #[test]
    fn what_never_fails_again_is_told() {
        assert_eq!(search("z", &["c"]), (None, 2));
    }
}
