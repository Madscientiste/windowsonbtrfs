//! Gets a branch ready for a pull request. It never pushes, and opens nothing.

use std::{collections::BTreeMap, fs, path::Path, process::Command};

use anyhow::{Context, Result, bail};
use clap::Parser;

use crate::{
    cli::{self, Cli, Part, TestArgs},
    commands::{
        build,
        changed::changed,
        test::{self, Shown},
    },
    event::{Check, Event},
    host,
    project::{DEFAULT_VM, Layer, Project, Test},
    runner::Script,
    source::{self, git},
    stop,
    timeline::Answer,
    ui::Ui,
};

/// Each checkout has its own, and Git ignores it. Each run writes it again.
const TEXT: &str = "target/pr.md";

pub fn setup(project: &Project, ui: &dyn Ui) -> Result<bool> {
    let root = &project.root;
    // One of an earlier run must not look like the result of this one.
    let _ = fs::remove_file(root.join(TEXT));
    let branch = check_branch(root)?;
    let problems = host::problems(project);
    need(&problems, &["Docker"])?;
    if Command::new("python3").arg("--version").output().is_err() {
        bail!("Python is not installed. Install the package python3, then run this again");
    }

    merge_dev(root, &branch)?;
    let head = git(root, &["rev-parse", "--short", "HEAD"])?;
    let summary = format!("is in your branch, which is now at {head}");
    ui.emit(&Event::Item {
        kind: "dev",
        name: "the newest dev",
        summary: &summary,
    });

    let push = root.join("tools/check/push.py");
    let mut push = Script::new("check before a push", push, Vec::new());
    push.show_output = true;
    push.rerun = Some("tools/check/push.py".into());
    push.only_looks = true;
    match push.run_in(project, ui)?.0 {
        _ if stop::requested() => bail!("stopped, and no test ran"),
        Answer::Passed => {}
        Answer::Failed(_) => {
            ui.emit(&Event::Summary {
                ok: false,
                message: "not ready, and no test ran: fix what the check found, commit it, then run this again",
            });
            return Ok(false);
        }
        Answer::Unclear(_) | Answer::DidNotRun => bail!(
            "tools/check/push.py could not run, so no test ran. It says why above. Repair that, then run this again"
        ),
    }

    let (ok, text) = run_tests(project, ui, &problems, &head)?;
    let now = git(root, &["rev-parse", "--short", "HEAD"])?;
    if now != head || !uncommitted(root)?.is_empty() {
        bail!(
            "your files changed while the tests ran, so the results fit no commit. Commit them, then run this again"
        );
    }
    fs::create_dir_all(root.join("target"))?;
    fs::write(root.join(TEXT), &text).with_context(|| format!("can't write {TEXT}"))?;
    ui.emit(&Event::Result {
        text: text.trim_end(),
    });
    let ready = ["not ready, a test did not pass", "ready"][usize::from(ok)];
    ui.emit(&Event::Summary {
        ok,
        message: &format!(
            "{ready}. Copy the text from {TEXT}, and add your notes in the pull request: each run writes that file again"
        ),
    });
    Ok(ok)
}

/// The name of the branch, when everything in it has a commit.
fn check_branch(root: &Path) -> Result<String> {
    for state in ["rebase-merge", "rebase-apply"] {
        if root
            .join(git(root, &["rev-parse", "--git-path", state])?)
            .exists()
        {
            bail!(
                "finish your rebase first, with: git rebase --continue. Or drop it with: git rebase --abort"
            );
        }
    }
    let branch = git(root, &["branch", "--show-current"])?;
    if ["", "dev", "main"].contains(&branch.as_str()) {
        let on = if branch.is_empty() {
            "no branch"
        } else {
            &branch
        };
        bail!(
            "you are on {on}, and a pull request needs a branch of its own. Make one with: git switch -c NAME"
        );
    }
    let files = uncommitted(root)?;
    if !files.is_empty() {
        bail!("commit these files first, with git add and git commit:\n{files}");
    }
    if git(root, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).is_ok() {
        bail!("end your merge first, with: git commit. Or drop it with: git merge --abort");
    }
    Ok(branch)
}

fn uncommitted(root: &Path) -> Result<String> {
    git(root, &["status", "--porcelain", "--untracked-files=normal"])
}

fn merge_dev(root: &Path, branch: &str) -> Result<()> {
    let dev = source::dev(root, true)
        .context("can't get the newest dev. Check your internet, then run this again. Git said")?;
    if git(root, &["diff", "--quiet", &format!("{dev}...HEAD")]).is_ok() {
        bail!("this branch changes nothing in dev yet, so there is nothing to send");
    }
    let old = git(root, &["rev-parse", "HEAD"])?;
    let message = format!("Merge dev into {branch}");
    // A person's own settings can refuse a merge commit.
    let Err(error) = git(root, &["merge", "--no-ff", "-m", &message, &dev]) else {
        // This program is the one from before, and may not know what the new tests say.
        if git(root, &["diff", "--quiet", &old, "HEAD", "--", "apps/wob"]).is_err() {
            bail!(
                "the newest dev is in your branch now, and it changed wob itself. Run the same command again"
            );
        }
        return Ok(());
    };
    let files = git(root, &["diff", "--name-only", "--diff-filter=U"])?;
    let _ = git(root, &["merge", "--abort"]);
    if files.is_empty() {
        return Err(error.context("can't merge dev, so your branch is as it was. Git said"));
    }
    bail!(
        "dev and your branch change the same lines. Your branch is as it was. Type git merge {dev}, repair these \
         files, commit them, then run this again:\n{files}"
    )
}

/// Stops when this computer misses one of these.
fn need(problems: &[Check], names: &[&str]) -> Result<()> {
    if let Some(check) = problems.iter().find(|check| names.contains(&check.name)) {
        let fix = check.fix.as_deref().unwrap_or_default();
        let Check { name, detail, .. } = check;
        bail!("{name}: {detail}. Do this, then run this again: {fix}");
    }
    Ok(())
}

/// Returns whether each test that ran has passed, and the text for the pull request.
fn run_tests(
    project: &Project,
    ui: &dyn Ui,
    problems: &[Check],
    head: &str,
) -> Result<(bool, String)> {
    let cli::Command::Test(mut args) = Cli::parse_from(["wob", "test", "--changed"]).command else {
        unreachable!("it is the command test");
    };
    let picked = changed(project, ui, project.tests()?, &args)?;
    let (mut tests, mut not_tested) = (Vec::new(), picked.left_out);
    let no_vm = problems.iter().find(|check| check.name == "Virtualization");
    let no_base = project.check_vm(DEFAULT_VM).is_err();
    let needed = picked.tests.len();
    for test in picked.tests {
        let reason = match no_vm {
            _ if test.about.layer == Layer::Quick => None,
            Some(check) => Some(format!("it needs a VM. On this computer, {}", check.detail)),
            None if no_base && test.uses_vm() => Some(format!(
                "it needs the VM {DEFAULT_VM}, and this computer has none"
            )),
            None => None,
        };
        let Some(reason) = reason else {
            tests.push(test);
            continue;
        };
        ui.emit(&Event::Skipped {
            task: &test.name,
            reason: &reason,
        });
        not_tested.push((test.name, reason));
    }
    if let Some(check) = no_vm
        && tests.len() < needed
    {
        ui.emit(&Event::Check(check));
    }

    let (mut ok, mut shown) = (true, Vec::new());
    if !tests.is_empty() {
        need(problems, &["Lab tools"])?;
        if tests.iter().any(|test| test.about.layer != Layer::Quick) {
            need(problems, &["uv"])?;
        }
        if !build_loader_once(project, ui)? {
            bail!("the quick tests need the boot loader, and it did not build");
        }
        (ok, shown) = test::run_picked(project, ui, &tests, &args)?;
    }
    args.mine = true;
    Ok((ok, text(head, &tests, &shown, not_tested, &args)))
}

/// Some quick tests use what the first build of the boot loader downloads. That build needs the driver's certificate.
fn build_loader_once(project: &Project, ui: &dyn Ui) -> Result<bool> {
    for entry in fs::read_dir(&project.lab)? {
        let name = entry?.file_name();
        if name.to_string_lossy().starts_with("bootloader") {
            return Ok(true);
        }
    }
    Ok(build::run(project, ui, Part::Driver)? && build::run(project, ui, Part::Bootloader)?)
}

/// The two parts of the template. `not_tested` has each test that did not start, with the reason.
fn text(
    head: &str,
    tests: &[Test],
    shown: &[(String, Shown)],
    mut not_tested: Vec<(String, String)>,
    args: &TestArgs,
) -> String {
    let mut tested = vec!["`tools/check/push.py`: passed".to_owned()];
    let (mut quick, mut quick_passed) = (0, 0);
    let mut slow = Vec::new();
    for test in tests {
        let result = shown.iter().find(|(name, _)| *name == test.name);
        let passed = matches!(result, Some((_, Shown::Passed)));
        if test.about.layer == Layer::Quick {
            quick += 1;
            quick_passed += usize::from(passed);
        } else if passed {
            slow.push(format!("`{}`: passed", test::rerun_command(&[test], args)));
        }
        let reason = match result {
            Some((_, Shown::Passed)) => continue,
            Some((_, Shown::Failed)) => "it failed",
            Some((_, Shown::NoResult)) => "it ran, and ended without a result",
            Some((_, Shown::SecondTry)) => "it passed only at the second try",
            None => "it did not start, because a quicker test did not pass",
        };
        not_tested.push((test.name.clone(), reason.into()));
    }
    if quick > 0 {
        tested.push(format!(
            "`tools/wob test --layer quick`: {quick_passed} of {quick} passed"
        ));
    }
    tested.extend(slow);
    if tests.is_empty() && not_tested.is_empty() {
        tested.push("No test reads the changed files".into());
    }

    let mut reasons = BTreeMap::<_, Vec<_>>::new();
    for (name, reason) in not_tested {
        reasons.entry(reason).or_default().push(format!("`{name}`"));
    }
    let list = |lines: Vec<String>| {
        lines
            .iter()
            .map(|line| format!("- {line}.\n"))
            .collect::<String>()
    };
    let reasons = reasons
        .iter()
        .map(|(reason, names)| format!("{}: {reason}", names.join(", ")));
    format!(
        "## Tested\n\nAt the commit {head}, with the newest `dev` in it:\n\n{}\n**Not tested:**\n\n{}\n\
         <!-- In the pull request, add here what you know was not checked. -->\n",
        list(tested),
        list(reasons.collect()),
    )
}
