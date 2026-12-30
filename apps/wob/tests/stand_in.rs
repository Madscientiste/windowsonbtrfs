//! Runs `wob` on a small made-up repository. Its scripts take the place of Docker and Windows.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

const SCRIPTS: &[(&str, &str)] = &[
    ("tools/lab/env.sh", ""),
    (
        "tests/fix/test.sh",
        r#"mkdir -p "$RUN_DIR/vm"; touch "$RUN_DIR/vm/disk.qcow2" "$RUN_DIR/vm/serial.log"
grep -q good "$LAB/vms/$1/btrfs.sys" || { echo "error: FAIL: the bug is there"; exit 1; }"#,
    ),
];

struct Repository(tempfile::TempDir);

impl Repository {
    fn new() -> Self {
        let new = Self(tempfile::tempdir().unwrap());
        for (path, text) in SCRIPTS {
            new.write(path, &format!("#!/usr/bin/env bash\nset -e\n{text}\n"));
            let mode = fs::Permissions::from_mode(0o755);
            fs::set_permissions(new.path().join(path), mode).unwrap();
        }
        let about = "summary = \"A test\"\nlayer = \"features\"\n";
        new.write("tests/fix/test.toml", about);
        new.write(".gitignore", ".lab/\n");
        for vm in ["win11", "win11-btrfs"] {
            new.write(&format!(".lab/vms/{vm}/os.txt"), "OsName: Windows\n");
            new.write(&format!(".lab/vms/{vm}/disk.qcow2"), "");
        }
        new.write(".lab/vms/win11/btrfs.sys", "good\n");
        new.write(".lab/vms/win11-btrfs/btrfs.sys", "bad\n");
        new.git(&["init", "-q"]);
        new.git(&["add", "."]);
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        new.git(&[&who[..], &["commit", "-qm", "first"]].concat());
        new.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        new
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn git(&self, args: &[&str]) {
        let git = Command::new("git")
            .current_dir(self.path())
            .args(args)
            .status();
        assert!(git.unwrap().success());
    }

    fn wob(&self, args: &[&str]) -> (Option<i32>, String) {
        let Output {
            status,
            stdout,
            stderr,
        } = Command::new(env!("CARGO_BIN_EXE_wob"))
            .current_dir(self.path())
            .env("LAB", self.path().join(".lab"))
            .env("WOB_COUNT_VMS", "0")
            .args(args)
            .output()
            .unwrap();
        (
            status.code(),
            String::from_utf8([stdout, stderr].concat()).unwrap(),
        )
    }
}

#[test]
fn a_test_gives_its_exit_code_and_keeps_only_its_logs() {
    let repository = Repository::new();
    let (code, text) = repository.wob(&["test", "fix"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("the bug is there"), "{text}");
    assert_eq!(repository.wob(&["test", "fix", "--vm", "win11"]).0, Some(0));

    let runs = fs::read_dir(repository.path().join(".lab/runs")).unwrap();
    let runs: Vec<_> = runs.map(|run| run.unwrap().path().join("vm")).collect();
    assert!(!runs.is_empty());
    for vm in runs {
        assert!(vm.join("serial.log").is_file());
        assert!(!vm.join("disk.qcow2").exists());
    }
}
