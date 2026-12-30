//! Runs `wob` on a small made-up repository. Its scripts take the place of Docker and Windows.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
    time::SystemTime,
};

const SCRIPTS: &[(&str, &str)] = &[
    (
        "tools/lab/env.sh",
        r#"make_room() { echo "$1" >>"$LAB/removed"; rm -rf "$LAB/vms/$1"; }"#,
    ),
    ("tools/lab/sign-efi.sh", ""),
    ("tools/lab/update-bootloader.sh", ""),
    (
        "tools/lab/vm.sh",
        // For a test with a `test.ps1`, `says.txt` has what it sends. The word STOP ends Windows.
        // `says-after-a.txt` takes its place when the test "a" ran before it, on the bad driver only.
        r#"mkdir -p "$RUN_DIR/out"; touch "$RUN_DIR/disk.qcow2"
if [ "$1" = again ]; then RUN_DIR="$2"; else cp -rT "$3" "$RUN_DIR/job"; fi
set -- "$1" "$2" "$RUN_DIR/job"
[ -f "$3/plan.txt" ] || { cp "$3/results.txt" "$RUN_DIR/out/"; exit; }
! grep -q ' .* .* ' "$3/plan.txt" || exec "$(dirname "$0")/cuts.sh" "$3"
echo "sha256 $(sha256sum <"$LAB/vms/$2/btrfs.sys")" >"$RUN_DIR/out/driver.txt"
bad=; ! grep -q bad "$LAB/vms/$2/btrfs.sys" || bad=yes
sed 's/ .*//' "$3/plan.txt" | tr '\n' ' ' >>"$LAB/shared"; echo >>"$LAB/shared"
n=0; ran=
while read -r name _; do
    says="$3/$name/says.txt"
    [ -z "$bad" ] || for one in $ran alone; do [ ! -f "$3/$name/says-after-$one.txt" ] || says="$3/$name/says-after-$one.txt"; done
    ran="$ran $name"
    while read -r line; do
        [ "$line" != STOP ] || { echo "error: Windows crashed"; exit 1; }
        n=$((n + 1)); echo "WOB $n $name $line" >>"$RUN_DIR/serial.log"
    done <"$says"
done <"$3/plan.txt""#,
    ),
    (
        // One start of tests that share power cuts. "saved-NAME" is the disk, and a disk that lies forgets the change.
        "tools/lab/cuts.sh",
        r#"vm="$(dirname "$1")"; n=0; writes=
say() { n=$((n + 1)); echo "WOB $n $*" >>"$vm/serial.log"; }
while read -r name cuts _ round; do
    round="${round%$'\r'}"
    if [ "$round" != 0 ]; then
        say "$name" START Check; safe="$(tail -n 1 "$1/$name/safe.txt")"
        if [ "$safe" = "$(cat "$vm/saved-$name")" ]; then say "$name" PASS "$safe"; say "$name" END Check 1 0
        else say "$name" FAIL "$safe is gone"; say "$name" END Check 0 1; fi
    fi
    if [ "$round" = "$cuts" ]; then say "$name" DONE; continue; fi
    writes=yes; say "$name" START Change
    [ -e "$LAB/disk-lies" ] && [ "$round" = 1 ] || echo "change $round" >"$vm/saved-$name"
    say "$name" SAFE "change $round"; say "$name" READY
done <"$1/plan.txt"
[ -n "$writes" ] || exit 0
until [ -e "$vm/quit" ]; do sleep 0.02; done
rm "$vm/quit"; printf 'WOB 99 half a li' >>"$vm/serial.log"; exit 1"#,
    ),
    ("tools/lab/qmp.py", r#"touch "$(dirname "$1")/quit""#),
    (
        "bin/mcopy",
        r#"to="${5#::/}"; cp "$4" "${3%/job.img@@1M}/$to""#,
    ),
    ("tools/lab/linux-vm.sh", ""),
    ("tools/lab/guest/run-tests.ps1", ""),
    (
        "tools/lab/check-disk.sh",
        r#"[ ! -e "$LAB/broken-disk" ] || { echo "error: a bad block"; exit 1; }"#,
    ),
    ("tools/lab/loaded-driver.cs", ""),
    ("tools/lab/answer/lab-runner.ps1", ""),
    (
        "tools/lab/update-driver.sh",
        r#"vm="$LAB/vms/$1-$BUILD"; mkdir "$vm"
echo "$BUILD" >"$vm/build"; echo "OsName: Windows" >"$vm/os.txt"; echo ready >>"$LAB/made""#,
    ),
    (
        "tools/lab/swap-driver.sh",
        r#"if flock -n "$LAB/locks/$1" true; then echo "error: FAIL: anybody could remove $1 now"; exit 1; fi
[ -f "$LAB/vms/$1/os.txt" ]; vm="$LAB/vms/$2"; mkdir "$vm"; cp "$DRIVER_DIR/btrfs.sys" "$vm/"
echo "$BUILD" >"$vm/build"; echo "OsName: Windows" >"$vm/os.txt"; echo vm >>"$LAB/made""#,
    ),
    (
        "system/driver/build.sh",
        r#"mkdir -p "$LAB/winbtrfs-$BUILD"; cp "$(dirname "$0")/driver.c" "$LAB/winbtrfs-$BUILD/btrfs.sys"; echo driver >>"$LAB/made""#,
    ),
    (
        "system/bootloader/build.sh",
        r#"work="$LAB/cache/bootloader-build-$BUILD"; mkdir -p "$LAB/cache"; mkdir "$work"
[ ! -e "$LAB/stop" ]; mkdir -p "$LAB/bootloader-$BUILD"; echo loader >>"$LAB/made""#,
    ),
    (
        "tests/fix/test.sh",
        r#"mkdir -p "$RUN_DIR/vm/out"; touch "$RUN_DIR/vm/disk.qcow2" "$RUN_DIR/vm/serial.log"
[ -e "$LAB/silent" ] || echo "sha256 $(cat "$LAB/vms/$1/btrfs.sys" "$LAB/other" 2>/dev/null | sha256sum | cut -d' ' -f1) x" >"$RUN_DIR/vm/out/driver.txt"
grep -q good "$LAB/vms/$1/btrfs.sys" || {
    [ ! -e "$LAB/trouble" ] || install -D "$LAB/trouble" "$RUN_DIR/$(cat "$LAB/trouble-in")"
    echo "error: FAIL: the bug is there"; exit 1; }"#,
    ),
    (
        "tests/other/test.sh",
        r#"[ -z "$INSIDE" ] || "$WOB" test fix --mine >/dev/null || true
[ -d "$LAB/vms/$1" ] || { echo "error: FAIL: the VM went away during the test"; exit 1; }
mkdir -p "$RUN_DIR/out"; echo "sha256 $(sha256sum <"$LAB/vms/$1/btrfs.sys")" >"$RUN_DIR/out/driver.txt""#,
    ),
];

#[rustfmt::skip]
const COMMIT: &[&str] = &[
    "-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "--allow-empty", "-qm", "one",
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
        new.write(".lab/vms/win11-btrfs/btrfs.sys", "bad\n");
        new.git(&["init", "-q"]);
        new.git(&["add", "."]);
        new.git(COMMIT);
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
        self.start(args, &[])
    }

    /// The test starts another `wob` while it runs.
    fn wob_inside(&self, args: &[&str]) -> (Option<i32>, String) {
        self.start(args, &[("INSIDE", "1")])
    }

    fn start(&self, args: &[&str], env: &[(&str, &str)]) -> (Option<i32>, String) {
        let bin = self.path().join("bin").display().to_string();
        let path = bin + ":" + &std::env::var("PATH").unwrap();
        let Output {
            status,
            stdout,
            stderr,
        } = Command::new(env!("CARGO_BIN_EXE_wob"))
            .current_dir(self.path())
            .env("LAB", self.path().join(".lab"))
            .env("WOB_COUNT_VMS", "0")
            .env("WOB_FREE_GB", "0")
            .env("WOB_FAST_CUTS", "1")
            .env("PATH", path)
            .env("INSIDE", "")
            .env("WOB", env!("CARGO_BIN_EXE_wob"))
            .env_remove("DEFINE")
            .envs(env.iter().copied())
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
fn a_build_that_stopped_halfway_is_made_again() {
    let repository = Repository::new();
    let mine = ["test", "other", "--mine"];
    repository.write(".lab/stop", "");
    assert_eq!(repository.wob(&mine).0, Some(2));
    fs::remove_file(repository.path().join(".lab/stop")).unwrap();
    repository.made();
    let (code, text) = repository.wob(&mine);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(repository.made(), "loader ready vm");
}

/// VMs that nobody used for a long time, older than all others.
fn old_vms(repository: &Repository, builds: &[&str]) {
    for build in builds {
        let vm = format!(".lab/vms/win11-btrfs-{build}");
        repository.write(&format!("{vm}/build"), &format!("{build}\n"));
        repository.write(&format!("{vm}/os.txt"), "OsName: Windows\n");
        repository.write(&format!("{vm}/disk.qcow2"), "");
    }
}

#[test]
fn a_vm_of_a_person_stays() {
    let repository = Repository::new();
    let theirs = ["wob-fix", "wob-mybranch", "wob-12345", "wob-123456789"];
    old_vms(&repository, &theirs);
    old_vms(
        &repository,
        &["wob-0000000a", "wob-0000000b", "wob-0000000c"],
    );
    old_vms(
        &repository,
        &["wob-0000000d", "wob-0000000e", "wob-0000000f"],
    );
    let lock = ".lab/locks/win11-btrfs-wob-0000000a";
    repository.write(lock, "");
    let lock = fs::File::open(repository.path().join(lock)).unwrap();
    lock.set_modified(SystemTime::UNIX_EPOCH).unwrap();
    repository.wob(&["test", "fix", "--mine"]);
    let used = lock.metadata().unwrap().modified().unwrap();
    assert_eq!(used, SystemTime::UNIX_EPOCH, "to clean up is no use");
    let removed = fs::read_to_string(repository.path().join(".lab/removed")).unwrap();
    assert_eq!(removed, "win11-btrfs-wob-0000000a\n");
}

#[test]
fn a_vm_in_use_stays() {
    let old = [
        "wob-0000000a",
        "wob-0000000b",
        "wob-0000000c",
        "wob-0000000d",
        "wob-0000000e",
        "wob-0000000f",
    ];
    let oldest = "win11-btrfs-wob-0000000a";
    let repository = Repository::new();
    old_vms(&repository, &old);
    // Another `wob` cleans up in the middle of this test.
    let (code, text) = repository.wob_inside(&["test", "other", "--vm", oldest]);
    assert_eq!(code, Some(0), "{text}");

    let repository = Repository::new();
    old_vms(&repository, &old);
    // Here the oldest one is the base of the new one.
    let (code, text) = repository.wob(&["test", "other", "--mine", "--vm", oldest]);
    assert_eq!(code, Some(0), "{text}");
}

#[test]
fn only_a_quick_test_works_without_any_vm() {
    let repository = Repository::new();
    fs::remove_dir_all(repository.path().join(".lab/vms")).unwrap();
    let about = "summary = \"A test\"\nlayer = \"quick\"\nargs = []\n";
    repository.write("tests/quick/test.toml", about);
    let script = repository.path().join("tests/quick/test.sh");
    fs::copy("/bin/true", script).unwrap();
    for args in [&["test", "quick"][..], &["test", "--layer", "quick"]] {
        let (code, text) = repository.wob(args);
        assert_eq!(code, Some(0), "{text}");
    }
    for args in [["test", "other"], ["try", "-cdir"]] {
        let (code, text) = repository.wob(&args);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains("there is no VM named win11-btrfs"), "{text}");
    }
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

/// The test fails in the same way, but its logs tell of trouble that no driver made.
#[test]
fn trouble_in_any_log_of_a_run_is_no_proof() {
    for (file, trouble) in [
        (
            "vm.log",
            "error: QEMU exit 137 (124 means the run timed out)",
        ),
        ("cut-1/check.txt", "error: QEMU did not show the partition"),
        ("cut-1/linux.txt", "error: QEMU exit 137"),
        ("cut-1/linux.txt", "error: QEMU exit 124"),
        ("vm.log", "qemu-system-x86_64: terminating on signal 15"),
        ("vm.log", "error: the lab itself failed at: qemu-img"),
        ("check.txt", "check-disk.sh: line 47: 4242 Killed btrfs"),
        ("result-cut-1.txt", "the cut itself failed, see lost.txt"),
    ] {
        let repository = Repository::new();
        repository.write("system/driver/driver.c", "good\n");
        repository.write(".lab/trouble", &format!("{trouble}\n"));
        repository.write(".lab/trouble-in", file);
        let (code, text) = repository.wob(&["prove", "fix"]);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains("fix: UNCLEAR"), "{text}");
        assert!(
            text.contains(trouble.trim_start_matches("error: ")),
            "{text}"
        );
    }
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

/// The test passes only when its count in `.lab/tries` is this one or higher.
fn passes_at(repository: &Repository, name: &str, good: u32) {
    let about = "summary = \"A test\"\nlayer = \"damage\"\n";
    repository.write(&format!("tests/{name}/test.toml"), about);
    let script = format!(
        "#!/usr/bin/env bash\necho {name} >>\"$LAB/tries\"\n\
         [ \"$(grep -c '^{name}$' \"$LAB/tries\")\" -ge {good} ] || {{ echo \"FAIL: {name} broke\"; exit 1; }}\n"
    );
    let path = format!("tests/{name}/test.sh");
    repository.write(&path, &script);
    let mode = fs::Permissions::from_mode(0o755);
    fs::set_permissions(repository.path().join(path), mode).unwrap();
}

#[test]
fn a_second_try_is_never_a_plain_pass() {
    let repository = Repository::new();
    passes_at(&repository, "shaky", 2);
    let (code, text) = repository.wob(&["test", "shaky"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("FAIL: shaky broke"), "{text}");
    assert!(
        text.contains("0 passed, 1 passed only at the second try: shaky"),
        "{text}"
    );

    passes_at(&repository, "once", 2);
    let (code, text) = repository.wob(&["test", "once", "--once"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(!text.contains("second try"), "{text}");
}

#[test]
fn tests_that_run_side_by_side_are_all_told() {
    for jobs in ["1", "3"] {
        let repository = Repository::new();
        passes_at(&repository, "good", 1);
        passes_at(&repository, "shaky", 2);
        passes_at(&repository, "broken", 9);
        let (code, text) = repository.wob(&["test", "--layer", "damage", "--jobs", jobs]);
        assert_eq!(code, Some(1), "{text}");
        let sum = "1 passed, 1 failed: broken, 1 passed only at the second try: shaky";
        assert!(text.contains(sum), "{text}");
        assert_eq!(text.matches("FAIL: broken broke").count(), 2, "{text}");
        assert!(text.contains("test shaky again: passed"), "{text}");
    }
}

#[test]
fn a_layer_only_starts_when_the_one_below_passed() {
    let repository = Repository::new();
    repository.write("system/driver/driver.c", "good\n");
    passes_at(&repository, "last", 1);
    let layers = ["test", "--layer", "damage,features", "--mine", "--once"];
    let (code, text) = repository.wob(&layers);
    assert_eq!(code, Some(0), "{text}");
    let order = text.find("features: 2 passed").unwrap();
    assert!(order < text.find("damage: 1 passed").unwrap(), "{text}");

    let layers = ["test", "--layer", "damage,features", "--once"];
    let (code, text) = repository.wob(&layers);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("features: 1 passed, 1 failed: fix"), "{text}");
    assert!(text.contains("damage: skipped"), "{text}");
    assert!(!text.contains("test last"), "{text}");

    let (code, text) = repository.wob(&[&layers[..], &["--keep-going"]].concat());
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("damage: 1 passed"), "{text}");
}

#[test]
fn a_fail_line_of_a_job_fails_the_test() {
    let repository = Repository::new();
    let about = "summary = \"A test\"\nlayer = \"features\"\n";
    for (name, results) in [
        (
            "job-good",
            "PASS  one\r\nPASS  FAIL is only a word here\r\n",
        ),
        ("job-bad", "PASS  one\r\nFAIL  two  it broke\r\n"),
    ] {
        repository.write(&format!("tests/{name}/test.toml"), about);
        repository.write(&format!("tests/{name}/job/results.txt"), results);
    }
    assert_eq!(repository.wob(&["test", "job-good"]).0, Some(0));
    let (code, text) = repository.wob(&["test", "job-bad", "--once"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("FAIL  two  it broke"), "{text}");
    assert!(text.contains("FAILED"), "{text}");

    // The same failure, on purpose. That is only true on btrfs, and only with a page that says why.
    let known = |says| {
        let known = "\n[[known]]\ncheck = \"two\"\npage = \"docs/why.md\"\n";
        let known = format!("{about}{known}says = \"{says}\"\n");
        repository.write("tests/job-bad/test.toml", &known);
    };
    known("it broke");
    repository.write(".lab/vms/win11-btrfs/freeldr.ini", "");
    let (code, text) = repository.wob(&["test", "job-bad", "--once"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("a page in docs"), "{text}");
    repository.write("docs/why.md", "");
    let (code, text) = repository.wob(&["test", "job-bad", "--once"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("known: two: it broke"), "{text}");
    let ntfs = ["test", "job-bad", "--once", "--vm", "win11"];
    assert_eq!(repository.wob(&ntfs).0, Some(1));

    known("something else");
    let (code, text) = repository.wob(&["test", "job-bad", "--once"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("FAIL  two  it broke"), "{text}");
}

fn sharing(repository: &Repository, name: &str, says: &str) {
    let about = "summary = \"A test\"\nlayer = \"features\"\n";
    repository.write(&format!("tests/{name}/test.toml"), about);
    repository.write(&format!("tests/{name}/test.ps1"), "");
    repository.write(&format!("tests/{name}/says.txt"), &format!("{says}\n"));
}

const GOOD: &str = "START Change\nPASS one\nEND Change 1 0\nDONE";
const BAD: &str = "START Change\nFAIL two\nEND Change 0 1\nDONE";

/// Which tests ran in each Windows.
fn shared(repository: &Repository) -> String {
    let file = repository.path().join(".lab/shared");
    let text = fs::read_to_string(&file).unwrap_or_default();
    fs::write(file, "").unwrap();
    text.replace(" \n", "; ")
}

/// The screen keeps quiet about a test that passed, but names its log.
fn first_log(text: &str) -> String {
    let log = text
        .split(['(', ')'])
        .find_map(|part| part.strip_prefix("log: "));
    fs::read_to_string(log.unwrap()).unwrap()
}

#[test]
fn tests_share_a_windows_and_the_right_one_is_blamed() {
    let repository = Repository::new();
    repository.write(".lab/vms/win11-btrfs/freeldr.ini", "");
    let run = ["test", "a", "b", "c", "--together"];
    for name in ["a", "b", "c"] {
        sharing(&repository, name, GOOD);
    }
    let (code, text) = repository.wob(&run);
    assert_eq!(code, Some(0), "{text}");
    let log = first_log(&text);
    assert!(log.contains("the disk is sound"), "{log}");
    assert_eq!(shared(&repository), "a b c; ");
    assert_eq!(repository.wob(&["test", "b"]).0, Some(0));
    assert_eq!(shared(&repository), "b; ");

    let last = "summary = \"A test\"\nlayer = \"features\"\nlast = \"slow\"\n";
    repository.write("tests/a/test.toml", last);
    assert_eq!(repository.wob(&run).0, Some(0));
    assert_eq!(shared(&repository), "b c a; ");

    sharing(&repository, "a", GOOD);
    sharing(&repository, "b", BAD);
    let (code, text) = repository.wob(&run);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("2 passed, 1 failed: b"), "{text}");
    assert_eq!(shared(&repository), "a b c; b; ");

    // Windows stops during b, so nobody knows about a and c yet.
    sharing(&repository, "b", "START Change\nSTOP");
    let (code, text) = repository.wob(&run);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("2 passed, 1 failed: b"), "{text}");
    assert_eq!(shared(&repository), "a b c; a; b; c; ");

    // Only the disk is wrong, so each test must show that it was not the one.
    sharing(&repository, "b", GOOD);
    repository.write(".lab/broken-disk", "");
    let (code, text) = repository.wob(&run);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("0 passed, 3 failed: a, b, c"), "{text}");
    assert_eq!(shared(&repository), "a b c; a; b; c; ");
}

#[test]
fn a_test_in_one_file_must_reach_its_end() {
    let repository = Repository::new();
    for (says, code, told) in [
        (GOOD, 0, "PASS one"),
        (BAD, 1, "FAIL two"),
        ("START Change\nPASS one\nSTOP", 1, "Windows crashed"),
    ] {
        sharing(&repository, "a", says);
        let _ = fs::remove_dir_all(repository.path().join(".lab/runs"));
        let (given, text) = repository.wob(&["test", "a", "--once", "--seed", "7"]);
        assert_eq!(given, Some(code), "{text}");
        // The screen keeps quiet about a test that passed.
        assert_eq!(text.contains(told), code == 1, "{text}");
        let runs = fs::read_dir(repository.path().join(".lab/runs")).unwrap();
        let run = runs.last().unwrap().unwrap().path();
        let timeline = fs::read_to_string(run.join("timeline.jsonl")).unwrap();
        assert!(timeline.contains("seed 7, tests: a"), "{timeline}");
        assert!(timeline.contains(told), "{timeline}");
        assert!(!run.join("vm/disk.qcow2").exists());
    }
}

#[test]
fn a_replay_finds_the_tests_that_a_failure_needs() {
    let repository = Repository::new();
    let names = ["a", "b", "c", "d", "e"];
    for name in names {
        sharing(&repository, name, GOOD);
    }
    repository.write("tests/d/says-after-b.txt", &format!("{BAD}\n"));
    let (_, text) = repository.wob(&[&["test", "--together"], &names[..]].concat());
    assert!(text.contains("passed only at the second try: d"), "{text}");
    let run = text.split("wob replay ").nth(1).unwrap();
    let run = run.split_whitespace().next().unwrap();
    shared(&repository);

    let (code, text) = repository.wob(&["replay", run, "--times", "1"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("the smallest group that still fails: b, d"),
        "{text}"
    );
    assert!(shared(&repository).starts_with("d; a b c d e; "));

    repository.write("tests/d/says-after-b.txt", &format!("{GOOD}\n"));
    let (code, text) = repository.wob(&["replay", run]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("nothing failed again"), "{text}");
    assert_eq!(shared(&repository), "d; d; a b c d e; a b c d e; ");

    let (code, text) = repository.wob(&["replay", "nothing-like-it"]);
    assert_eq!(code, Some(2), "{text}");
}

#[test]
fn tests_that_share_a_windows_prove_a_fix_without_wrong_blame() {
    let repository = Repository::new();
    for name in ["a", "b", "c", "d"] {
        sharing(&repository, name, GOOD);
    }
    repository.write("tests/a/says-after-alone.txt", &format!("{BAD}\n"));
    repository.write("tests/c/says-after-a.txt", &format!("{BAD}\n"));
    // d fails for a reason of its own.
    repository.write("tests/d/says-after-alone.txt", &BAD.replace("two", "three"));
    repository.write("system/driver/driver.c", "good\n");
    let prove = ["prove", "a", "b", "c", "d", "--together", "--jobs", "1"];
    let (code, text) = repository.wob(&prove);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("a: proven"), "{text}");
    assert!(text.contains("b: PROVES NOTHING"), "{text}");
    assert!(text.contains("c: UNCLEAR"), "{text}");
    assert!(text.contains("d FAIL three"), "{text}");
    assert!(
        text.contains("it only fails beside other tests: FAIL two"),
        "{text}"
    );
    assert_eq!(shared(&repository), "a b c d; a; c; d; a b c d; ");
}

#[test]
fn tests_share_power_cuts_and_nothing_safe_may_be_lost() {
    let repository = Repository::new();
    repository.write(".lab/vms/win11-btrfs/freeldr.ini", "");
    for (name, cuts) in [("a", 1), ("b", 3)] {
        sharing(&repository, name, "");
        let about = format!("summary = \"A test\"\nlayer = \"damage\"\ncuts = {cuts}\n");
        repository.write(&format!("tests/{name}/test.toml"), &about);
    }
    let run = ["test", "a", "b", "--together", "--once"];
    let (code, text) = repository.wob(&run);
    assert_eq!(code, Some(0), "{text}");
    let log = first_log(&text);
    assert_eq!(log.matches("  power cut").count(), 3, "{log}");
    assert_eq!(log.matches("the disk is sound").count(), 4, "{log}");
    assert_eq!(log.matches("PASS change").count(), 1 + 3, "{log}");

    repository.write(".lab/disk-lies", "");
    let (code, text) = repository.wob(&run);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("FAIL change 1 is gone"), "{text}");
    assert!(text.contains("1 passed, 1 failed: b"), "{text}");
    fs::remove_file(repository.path().join(".lab/disk-lies")).unwrap();

    let linux = "#!/bin/sh\ntail -n 1 $2 | grep -q 'change 1' && exit 1; echo PASS looked\n";
    let script = repository.path().join("tests/a/after-cut.sh");
    fs::write(&script, linux.replace("change 1", "change 0")).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let (code, text) = repository.wob(&run);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("FAIL after-cut.sh stopped"), "{text}");
    assert!(text.contains("1 passed, 1 failed: a"), "{text}");
}

#[test]
fn nothing_starts_on_a_full_computer() {
    let repository = Repository::new();
    repository.write(".lab/big", &"x".repeat(3 << 20));
    let limit = |text: &str| repository.write(".lab/disk-limit", text);
    limit("1000 /tmp\n");
    let (code, text) = repository.wob(&["test", "other"]);
    assert_eq!(code, Some(0), "{text}");

    limit("1000 /no/such/folder\n");
    let (code, text) = repository.wob(&["test", "other"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("the folder /no/such/folder"), "{text}");

    limit("1000 /tmp\n");
    let (code, text) = repository.start(&["test", "other"], &[("WOB_FREE_GB", "9999999")]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("a run needs 9999999 GB"), "{text}");
    assert!(!text.contains("started"), "{text}");

    repository.write(".lab/disk-limit", "0");
    repository.write("system/driver/driver.c", "good\n");
    for args in [["test", "other"], ["prove", "fix"], ["try", "-cdir"]] {
        let (code, text) = repository.wob(&args);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains("over the limit of 0 GB"), "{text}");
    }
}

#[test]
fn piped_output_keeps_logs_benchmarks_errors_and_quoted_rerun() {
    let repo = Repository::new();
    let mode = fs::Permissions::from_mode(0o755);
    let add = |name: &str, layer: &str, script: &str| {
        let about = format!("summary=\"x\"\nlayer=\"{layer}\"\nargs=[]\n");
        repo.write(&format!("tests/{name}/test.toml"), &about);
        let path = format!("tests/{name}/test.sh");
        repo.write(&path, &format!("#!/usr/bin/env bash\n{script}\n"));
        fs::set_permissions(repo.path().join(path), mode.clone()).unwrap();
    };
    add("bench", "speed", "echo 'NTFS 100 MB/s'");
    let lost = r#"mkdir -p "$RUN_DIR/vm"; touch "$RUN_DIR/vm/disk.qcow2"; chmod 555 "$RUN_DIR/vm"
echo 'FAIL: real reason'; exit 1"#;
    add("lost", "quick", lost);
    let (code, text) = repo.wob(&["test", "bench"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("test bench: started (log:") && text.contains("NTFS 100 MB/s"),
        "{text}"
    );

    let (code, text) = repo.wob(&["test", "lost"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(
        text.contains("FAIL: real reason") && text.contains("again: cargo wob test lost"),
        "{text}"
    );
    for e in fs::read_dir(repo.path().join(".lab/runs")).unwrap() {
        let _ = fs::set_permissions(e.unwrap().path().join("vm"), mode.clone());
    }

    let (code, text) = repo.wob(&["test", "fix", "--", "two words", "$(x)"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("again: cargo wob test fix -- 'two words' '$(x)'"),
        "{text}"
    );
}

#[test]
fn tty_shows_output_without_stderr_and_falls_back_on_dumb_term() {
    let repo = Repository::new();
    repo.write(
        "tests/col/test.toml",
        "summary=\"x\"\nlayer=\"quick\"\nargs=[]\n",
    );
    let sh = "#!/usr/bin/env bash\nprintf '\\033[2JFAIL: bad\\007\\n'\nsleep 0.3\nexit 1\n";
    repo.write("tests/col/test.sh", sh);
    let mode = fs::Permissions::from_mode(0o755);
    fs::set_permissions(repo.path().join("tests/col/test.sh"), mode).unwrap();
    let run = |term, args| {
        let cmd = format!("'{}' {args}", env!("CARGO_BIN_EXE_wob"));
        let mut c = Command::new("script");
        c.args(["-qec", &cmd, "/dev/null"]).current_dir(repo.path());
        let out = c.env("TERM", term).env("NO_COLOR", "1").output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let no_err = run("xterm-256color", "test other 2>/dev/null");
    assert!(no_err.contains("[PASS]") && no_err.contains("test other"));
    let args = "test col -- 10 'two  words' 'a much longer argument here'";
    let live = run("xterm-256color", args);
    assert!(
        live.contains("test col") && live.contains("                    0s"),
        "{live:?}"
    );
    assert!(live.contains(&format!("cargo wob {args}")), "{live:?}");
    let dumb = run("dumb", "test col");
    assert!(dumb.contains("test col: started (log:") && dumb.contains("FAIL: bad"));
    assert!(!dumb.contains('\x1b') && !dumb.contains('\x07'), "{dumb:?}");
}

#[test]
fn dumb_term_prove_strips_control_codes() {
    let repo = Repository::new();
    let test = fs::read_to_string(repo.path().join("tests/fix/test.sh")).unwrap();
    let dirty = test.replace("the bug", "\x1b[2J\x07the bug");
    repo.write("tests/fix/test.sh", &dirty);
    repo.write("system/driver/driver.c", "still bad\n");
    let out = Command::new("script")
        .args(["-qec", concat!(env!("CARGO_BIN_EXE_wob"), " prove fix")])
        .arg("/dev/null")
        .current_dir(repo.path())
        .envs([("TERM", "dumb"), ("WOB_COUNT_VMS", "0")])
        .env("LAB", repo.path().join(".lab"))
        .output();
    let text = String::from_utf8(out.unwrap().stdout).unwrap();
    assert!(text.contains("the bug is there"), "{text}");
    assert!(!text.contains(['\x1b', '\x07']), "{text:?}");
}
