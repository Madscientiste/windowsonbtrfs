//! Runs `wob` on a small made-up repository. Its scripts take the place of Docker and Windows.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

const SCRIPTS: &[(&str, &str)] = &[
    (
        "tools/lab/env.sh",
        r#"make_room() { echo "$1" >>"$LAB/removed"; rm -rf "$LAB/vms/$1"; }"#,
    ),
    ("tools/lab/sign-efi.sh", ""),
    ("tools/lab/update-bootloader.sh", ""),
    ("tools/lab/vm.sh", ""),
    ("tools/lab/linux-vm.sh", ""),
    ("tools/lab/loaded-driver.cs", ""),
    ("tools/lab/answer/lab-runner.ps1", ""),
    (
        "tools/lab/update-driver.sh",
        r#"vm="$LAB/vms/$1-$BUILD"; mkdir "$vm"
echo "$BUILD" >"$vm/build"; echo "OsName: Windows" >"$vm/os.txt"; echo ready >>"$LAB/made""#,
    ),
    (
        "tools/lab/swap-driver.sh",
        r#"[ -f "$LAB/vms/$1/os.txt" ]; vm="$LAB/vms/$2"; mkdir "$vm"; cp "$DRIVER_DIR/btrfs.sys" "$vm/"
echo "$BUILD" >"$vm/build"; echo "OsName: Windows" >"$vm/os.txt"; echo vm >>"$LAB/made""#,
    ),
    (
        "system/driver/build.sh",
        r#"mkdir -p "$LAB/winbtrfs-$BUILD"; cp "$(dirname "$0")/driver.c" "$LAB/winbtrfs-$BUILD/btrfs.sys"; echo driver >>"$LAB/made""#,
    ),
    (
        "system/bootloader/build.sh",
        r#"mkdir -p "$LAB/bootloader-$BUILD"; echo loader >>"$LAB/made""#,
    ),
    (
        "tests/fix/test.sh",
        r#"out="$RUN_DIR/vm/out"; mkdir -p "$out"
[ -e "$LAB/silent" ] || echo "sha256 $(cat "$LAB/vms/$1/btrfs.sys" "$LAB/other" 2>/dev/null | sha256sum | cut -d' ' -f1) x" >"$out/driver.txt"
grep -q good "$LAB/vms/$1/btrfs.sys" || { echo "error: FAIL: the bug is there"; exit 1; }"#,
    ),
    (
        "tests/other/test.sh",
        r#"mkdir -p "$RUN_DIR/out"; echo "sha256 $(sha256sum <"$LAB/vms/$1/btrfs.sys")" >"$RUN_DIR/out/driver.txt"; echo PASS"#,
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
        for test in ["fix", "other"] {
            let about = "summary = \"A test\"\nlayer = \"features\"\n";
            new.write(&format!("tests/{test}/test.toml"), about);
        }
        new.write("system/driver/driver.c", "bad\n");
        new.write(".gitignore", ".lab/\n");
        for vm in ["win11", "win11-btrfs"] {
            new.write(&format!(".lab/vms/{vm}/os.txt"), "OsName: Windows\n");
            new.write(&format!(".lab/vms/{vm}/disk.qcow2"), "");
        }
        new.write(".lab/vms/win11/btrfs.sys", "good\n");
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
            .env_remove("DEFINE")
            .args(args)
            .output()
            .unwrap();
        (
            status.code(),
            String::from_utf8([stdout, stderr].concat()).unwrap(),
        )
    }

    /// What was built since the last call.
    fn made(&self) -> String {
        let file = self.path().join(".lab/made");
        let mut made: Vec<_> = fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        let _ = fs::remove_file(file);
        made.sort();
        made.join(" ")
    }
}

#[test]
fn a_test_runs_on_my_own_driver_and_what_exists_is_used_again() {
    let repository = Repository::new();
    let mine = ["test", "fix", "--mine"];
    let (code, text) = repository.wob(&mine);
    assert_eq!(code, Some(1), "{text}");
    assert_eq!(repository.made(), "driver loader ready vm");

    // No commit: a test runs on the files as they are.
    repository.write("system/driver/driver.c", "good\n");
    let (code, text) = repository.wob(&mine);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(repository.made(), "driver vm");
    assert_eq!(repository.wob(&mine).0, Some(0));
    assert_eq!(repository.made(), "");

    repository.write("system/driver/driver.c", "bad\n");
    assert_eq!(repository.wob(&mine).0, Some(1));
    assert_eq!(repository.made(), "", "the first build is still there");
}

#[test]
fn a_build_that_stopped_halfway_is_not_used() {
    let repository = Repository::new();
    let script = repository.path().join("system/bootloader/build.sh");
    let whole = fs::read_to_string(&script).unwrap();
    fs::write(&script, format!("{whole}[ ! -e \"$LAB/stop\" ]\n")).unwrap();
    repository.write(".lab/stop", "");
    assert_eq!(repository.wob(&["test", "fix", "--mine"]).0, Some(2));
    fs::remove_file(repository.path().join(".lab/stop")).unwrap();
    repository.made();
    repository.wob(&["test", "fix", "--mine"]);
    assert_eq!(repository.made(), "loader ready vm");
}

#[test]
fn only_the_last_vms_stay() {
    let repository = Repository::new();
    for round in 0..6 {
        repository.write("system/driver/driver.c", &format!("good {round}\n"));
        assert_eq!(repository.wob(&["test", "fix", "--mine"]).0, Some(0));
    }
    let removed = fs::read_to_string(repository.path().join(".lab/removed")).unwrap();
    assert_eq!(removed.lines().count(), 1, "{removed}");
    let vms = fs::read_dir(repository.path().join(".lab/vms"))
        .unwrap()
        .count();
    // Two are the lab's own, and 5 stay. The last round made one after the cleaning.
    assert_eq!(vms, 2 + 5 + 1);
    assert!(!removed.contains("ready"), "{removed}");
}

#[test]
fn a_fix_is_proven_and_what_exists_is_used_again() {
    let repository = Repository::new();
    let (code, text) = repository.wob(&["prove", "fix"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("nothing to prove"), "{text}");

    repository.write("system/driver/driver.c", "good\n");
    let (code, text) = repository.wob(&["prove", "fix", "--ntfs", "--times", "2"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(r#"fix: proven. before: failed 2 of 2: "FAIL: the bug is there", now: passed 2 of 2, on NTFS: passed 2 of 2"#), "{text}");
    assert_eq!(repository.made(), "driver driver loader ready vm vm");

    let (code, text) = repository.wob(&["prove", "fix", "other"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("other: PROVES NOTHING"), "{text}");
    assert!(text.contains("1 of 2 proven"), "{text}");
    assert_eq!(repository.made(), "");
}

#[test]
fn a_fix_that_does_not_work_is_told_to_programs() {
    let repository = Repository::new();
    repository.write("system/driver/driver.c", "still bad\n");
    let (code, text) = repository.wob(&["prove", "fix", "--json"]);
    assert_eq!(code, Some(1), "{text}");
    let verdict = text
        .lines()
        .find(|line| line.contains(r#""event":"verdict""#));
    let verdict: serde_json::Value = serde_json::from_str(verdict.unwrap()).unwrap();
    assert_eq!(verdict["verdict"], "still_fails");
    assert_eq!(verdict["now"]["reason"], "FAIL: the bug is there");
    assert!(Path::new(verdict["now"]["log"].as_str().unwrap()).is_file());
}

#[test]
fn a_vm_with_another_driver_stops_everything() {
    let repository = Repository::new();
    repository.write("system/driver/driver.c", "good\n");
    repository.write(".lab/silent", "");
    let (code, text) = repository.wob(&["prove", "fix"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("UNCLEAR"), "{text}");
    assert!(text.contains("never said which driver"), "{text}");

    fs::remove_file(repository.path().join(".lab/silent")).unwrap();
    repository.write(".lab/other", "changed after the build");
    let (code, text) = repository.wob(&["prove", "fix"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(
        text.contains("Windows did not run the driver of this build"),
        "{text}"
    );
}
