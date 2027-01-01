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
        script("tests/quick/test.sh", "true");
        let about = "summary = \"A test\"\nlayer = \"quick\"\n";
        repository.write("tests/quick/test.toml", about);
        repository.write("tests/covers.toml", COVERS);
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
