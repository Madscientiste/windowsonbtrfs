//! The branch of the user, and `dev` of the real project.

use super::*;

const COVERS: &str = "whole = [\"features\"]\nnothing = [\"docs/\"]\nunsure = []\n[core]\ntests = []\nfiles = []\n\
                      [tests]\n\"system/driver/driver.c\" = [\"fix\"]\n\"far.txt\" = [\"other\"]\n";
/// As on GitHub. Git takes a folder for it.
const PROJECT: &str = "https://github.com/Madscientiste/windowsonbtrfs.git";

/// Somebody's own copy of the project, on the branch `topic`. Its `dev` is older than the one of the real project.
struct Fork {
    repository: Repository,
    project: tempfile::TempDir,
}

impl Fork {
    fn new() -> Self {
        let repository = Repository::new();
        let script = |path: &str, text: &str| {
            repository.write(path, &format!("#!/usr/bin/env bash\n{text}\n"));
            let mode = fs::Permissions::from_mode(0o755);
            fs::set_permissions(repository.path().join(path), mode).unwrap();
        };
        script(
            "tools/check/push.py",
            r#"echo "checked against $(tools/dev.sh)"; [ ! -e "$LAB/stop" ] || { kill -INT $PPID; exec sleep 9; }
exit "$(cat "$LAB/private" 2>/dev/null || echo 0)""#,
        );
        script("tests/quick/test.sh", r#"[ ! -e "$LAB/broken" ]"#);
        let about = "summary = \"A test\"\nlayer = \"quick\"\n";
        repository.write("tests/quick/test.toml", about);
        let about = "summary = \"A test\"\nlayer = \"quick\"\nneeds = \"DISK\"\n";
        repository.write("tests/needy/test.toml", about);
        repository.write("tests/covers.toml", COVERS);
        repository.write(".gitignore", ".lab/\ntarget/\n");
        for (key, value) in [("name", "t"), ("email", "t@example.com")] {
            repository.git(&["config", &format!("user.{key}"), value]);
        }
        let project = tempfile::tempdir().unwrap();
        let folder = project.path().to_str().unwrap();
        repository.git(&["init", "-q", "--bare", folder]);
        repository.git(&["config", &format!("url.{folder}.insteadOf"), PROJECT]);
        repository.git(&["remote", "add", "origin", "https://example.com/me/copy.git"]);
        let new = Self {
            repository,
            project,
        };
        new.commit("docs/old.md", "old\n");
        new.repository
            .git(&["update-ref", "refs/remotes/origin/dev", "HEAD"]);
        new.repository.git(&["branch", "-M", "old"]);
        new.repository.git(&["switch", "-qc", "theirs"]);
        new.commit("far.txt", "of somebody else\n");
        new.repository
            .git(&["push", "-q", PROJECT, "theirs:refs/heads/dev"]);
        new.repository.git(&["switch", "-qc", "topic", "old"]);
        new.repository.git(&["branch", "-qD", "theirs"]);
        new
    }

    fn commit(&self, path: &str, text: &str) {
        self.repository.write(path, text);
        self.repository.git(&["add", "."]);
        self.repository.git(COMMIT);
    }

    fn ask(&self, args: &[&str]) -> String {
        let mut git = Command::new("git");
        let output = git.current_dir(self.repository.path()).args(args).output();
        String::from_utf8(output.unwrap().stdout).unwrap()
    }

    fn setup(&self, missing: &str) -> (Option<i32>, String) {
        self.repository
            .start(&["pr", "setup"], &[("WOB_MISSING", missing)])
    }

    /// It can't run, says why, and changes nothing.
    fn refuses(&self, missing: &str, why: &str) {
        let state = || self.ask(&["log", "--format=%H", "-1"]) + &self.ask(&["status", "-sb"]);
        let before = state();
        let (code, text) = self.setup(missing);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains(why), "{text}");
        assert_eq!(state(), before);
        assert!(!text.contains("started"), "{text}");
    }

    /// What the file for the pull request says was tested, and what was not.
    fn text(&self) -> (String, String) {
        let text = fs::read_to_string(self.repository.path().join("target/pr.md")).unwrap();
        let (tested, not) = text.split_once("**Not tested:**").unwrap();
        (tested.into(), not.into())
    }
}

#[test]
fn a_fork_compares_with_dev_of_the_real_project() {
    for (remote, dev) in [
        (None, "refs/wob/dev"),
        (Some("the.project"), "the.project/dev"),
    ] {
        let fork = Fork::new();
        if let Some(name) = remote {
            fork.repository.git(&["remote", "add", name, PROJECT]);
        }
        let run = |args: &[&str]| {
            let mut script = Command::new(fork.repository.path().join("tools/dev.sh"));
            String::from_utf8(script.args(args).output().unwrap().stdout).unwrap()
        };
        let mine = || fork.ask(&["remote", "-v"]) + &fork.ask(&["rev-parse", "origin/dev"]);
        let before = mine();
        assert_eq!(run(&[]), "origin/dev\n");
        assert_eq!(run(&["--fetch"]), format!("{dev}\n"));
        assert_eq!(run(&[]), format!("{dev}\n"));
        assert_eq!(mine(), before);

        fork.repository.git(&["merge", "-q", "--no-edit", dev]);
        fork.commit("system/driver/driver.c", "good\n");
        let (code, text) = fork.repository.wob(&["test", "--changed"]);
        assert_eq!(code, Some(0), "{text}");
        // The file of somebody else would run `other`.
        assert!(
            text.contains("test fix") && !text.contains("test other"),
            "{text}"
        );

        // Without internet.
        fs::remove_file(fork.project.path().join("HEAD")).unwrap();
        assert_eq!(run(&["--fetch"]), "");
        assert_eq!(run(&[]), format!("{dev}\n"));
    }
}

#[test]
fn a_change_for_the_quick_tests_needs_no_vm() {
    let fork = Fork::new();
    fs::remove_dir_all(fork.repository.path().join(".lab/vms")).unwrap();
    fork.commit("tests/quick/more.txt", "new\n");
    let (code, text) = fork.repository.wob(&["test", "--changed"]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(fork.repository.made(), "");
}

#[test]
fn a_fork_gets_the_newest_dev_of_the_real_project() {
    for remote in [None, Some("the.project")] {
        let fork = Fork::new();
        if let Some(name) = remote {
            fork.repository.git(&["remote", "add", name, PROJECT]);
        }
        fork.commit("system/driver/driver.c", "good\n");
        let before = fork.ask(&["remote", "-v"]) + &fork.ask(&["rev-parse", "origin/dev"]);
        let (code, text) = fork.setup("");
        assert_eq!(code, Some(0), "{text}");
        let dev = remote.map_or("refs/wob/dev".into(), |name| format!("{name}/dev"));
        assert!(text.contains(&format!("checked against {dev}")), "{text}");
        assert!(fork.repository.path().join("far.txt").is_file());
        let parents = fork.ask(&["log", "-1", "--format=%p %s"]);
        assert!(parents.ends_with(" Merge dev into topic\n"), "{parents}");
        assert_eq!(parents.split(' ').count(), 6, "{parents}");
        // The file of somebody else would run this one.
        assert!(!text.contains("test other"), "{text}");
        let after = fork.ask(&["remote", "-v"]) + &fork.ask(&["rev-parse", "origin/dev"]);
        assert_eq!(before, after);

        let (tested, not) = fork.text();
        let head = fork.ask(&["rev-parse", "--short", "HEAD"]);
        assert!(tested.contains(&format!("commit {},", head.trim())));
        assert!(tested.contains("- `tools/wob test --layer quick`: 1 of 1 passed.\n"));
        assert!(tested.contains("- `tools/wob test fix --mine`: passed.\n"));
        assert!(not.contains("In the pull request, add here"), "{not}");
        assert!(text.contains("each run writes that file again"), "{text}");
        assert!(not.contains("- `needy`: it needs DISK.\n"), "{not}");
        assert!(
            text.contains(&tested) && text.contains(not.trim()),
            "{text}"
        );
        assert_eq!(fork.ask(&["status", "--porcelain"]), "");
    }
}

#[test]
fn a_new_wob_does_the_rest_itself() {
    let fork = Fork::new();
    fork.commit("docs/page.md", "new\n");
    fork.repository.git(&["fetch", "-q", PROJECT, "dev:theirs"]);
    fork.repository.git(&["switch", "-q", "theirs"]);
    fork.commit("apps/wob/src/new.rs", "new\n");
    fork.repository.git(&["push", "-q", PROJECT, "theirs:dev"]);
    fork.repository.git(&["switch", "-q", "topic"]);
    let (code, text) = fork.setup("");
    assert_eq!(code, Some(2), "{text}");
    assert!(
        text.contains("changed wob itself. Run the same command again"),
        "{text}"
    );
    assert!(!text.contains("started"), "{text}");
    assert_eq!(fork.setup("").0, Some(0));
}

#[test]
fn a_conflict_leaves_the_branch_as_it_was() {
    let fork = Fork::new();
    fork.commit("far.txt", "mine\n");
    fork.refuses("", "Type git merge refs/wob/dev, repair these files, commit them, then run this again:\nfar.txt");
    assert!(!fork.repository.path().join(".git/MERGE_HEAD").exists());
}

#[test]
fn what_is_not_ready_stops_at_once() {
    let fork = Fork::new();
    fork.refuses("", "changes nothing in dev yet");
    let fork = Fork::new();
    fork.commit("docs/page.md", "new\n");
    fork.refuses(
        "Docker",
        "Docker: it is missing. Do this, then run this again: install it",
    );
    fork.repository.write("docs/more.md", "new\n");
    fork.refuses(
        "",
        "commit these files first, with git add and git commit:\n?? docs/more.md",
    );
    fork.repository.git(&["add", "."]);
    fork.repository.git(COMMIT);
    fork.repository.git(&["switch", "-q", "--detach"]);
    fork.refuses("", "you are on no branch");
    let rebase = fork.repository.path().join(".git/rebase-merge");
    fs::create_dir(&rebase).unwrap();
    fork.refuses("", "finish your rebase first");
    fs::remove_dir(rebase).unwrap();
    fork.repository.git(&["switch", "-qc", "dev"]);
    fork.refuses("", "you are on dev");
    fork.repository.git(&["switch", "-q", "topic"]);
    fs::remove_file(fork.project.path().join("HEAD")).unwrap();
    fork.refuses("", "can't get the newest dev. Check your internet");
}

#[test]
fn without_a_vm_the_quick_tests_run_and_the_others_are_named() {
    for (missing, why) in [
        (
            "Virtualization",
            "it needs a VM. On this computer, it is missing",
        ),
        (
            "",
            "it needs the VM win11-btrfs, and this computer has none",
        ),
    ] {
        let fork = Fork::new();
        fork.commit("system/driver/driver.c", "good\n");
        if missing.is_empty() {
            fs::remove_dir_all(fork.repository.path().join(".lab/vms")).unwrap();
        }
        let (code, text) = fork.setup(missing);
        assert_eq!(code, Some(0), "{text}");
        let (tested, not) = fork.text();
        assert!(tested.contains("1 of 1 passed"), "{tested}");
        assert!(!tested.contains("fix"), "{tested}");
        assert!(not.contains(&format!("- `fix`: {why}.\n")), "{not}");
        // The quick tests need one build of the boot loader, and the next run needs no other.
        assert_eq!(fork.repository.made(), "driver loader");
        assert_eq!(fork.setup(missing).0, Some(0));
        assert_eq!(fork.repository.made(), "");
    }
}

#[test]
fn what_did_not_pass_is_never_told_as_passed() {
    let fork = Fork::new();
    fork.commit("system/driver/driver.c", "still bad\n");
    let (code, text) = fork.setup("");
    assert_eq!(code, Some(1), "{text}");
    let (tested, not) = fork.text();
    assert!(!tested.contains("fix"), "{tested}");
    assert!(not.contains("- `fix`: it failed.\n"), "{not}");

    fork.repository.write(".lab/broken", "");
    let (code, text) = fork.setup("");
    assert_eq!(code, Some(1), "{text}");
    let (tested, not) = fork.text();
    assert!(tested.contains("0 of 1 passed"), "{tested}");
    assert!(not.contains("- `quick`: it failed.\n"), "{not}");
    assert!(not.contains("- `fix`: it did not start, because"), "{not}");

    fork.repository.write(".lab/private", "1");
    let (code, text) = fork.setup("");
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("no test ran") && !text.contains("test quick"),
        "{text}"
    );
    assert!(text.contains("fix what the check found"), "{text}");
    assert!(!fork.repository.path().join("target/pr.md").exists());

    for (file, why) in [
        ("private", "push.py could not run, so no test ran"),
        ("stop", "error: stopped, and no test ran"),
    ] {
        fork.repository.write(&format!(".lab/{file}"), "2");
        let (code, text) = fork.setup("");
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains(why), "{text}");
        assert!(!text.contains("fix what"), "{text}");
    }
}

#[test]
fn a_change_of_docs_needs_no_test() {
    let fork = Fork::new();
    fork.commit("docs/page.md", "new\n");
    let (code, text) = fork.setup("Lab tools,Virtualization");
    assert_eq!(code, Some(0), "{text}");
    let (tested, not) = fork.text();
    assert!(tested.contains("- `tools/check/push.py`: passed.\n"));
    assert!(tested.contains("- No test reads the changed files.\n"));
    assert!(!text.contains("Virtualization"), "{text}");
    assert!(!not.contains("\n- "), "{not}");
    assert_eq!(fork.repository.made(), "");
    fork.commit("system/driver/driver.c", "good\n");
    let (code, text) = fork.setup("Lab tools,Virtualization");
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("Lab tools: it is missing. Do this"), "{text}");
}

#[test]
fn the_old_driver_comes_from_this_branch() {
    let repository = Repository::new();
    repository.git(&["switch", "-qc", "other"]);
    repository.git(COMMIT);
    repository.git(&["switch", "-q", "-"]);
    repository.write("system/driver/driver.c", "good\n");
    let (code, text) = repository.wob(&["prove", "fix", "--before", "other"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("is not in your branch"), "{text}");
}
