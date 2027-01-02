//! `wob` and tools/lab/place.py hand out the same places for VMs. `sleep` takes the place of a VM.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    thread::sleep,
    time::Duration,
};

const PLACE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/lab/place.py");

fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = Command::new("git")
        .args(["init", "-q"])
        .arg(root)
        .status()
        .unwrap();
    assert!(git.success());
    for (name, script) in [
        // Holds its places until the test takes the file away.
        (
            "holds",
            "touch ../.lab/started; while [ -e ../.lab/started ]; do sleep 0.05; done",
        ),
        ("starts", "\"$PLACE\" touch ../.lab/started"),
    ] {
        let folder = root.join("tests").join(name);
        fs::create_dir_all(&folder).unwrap();
        let about = "summary = \"\"\nlayer = \"features\"\nargs = []\nvms = 4\n";
        fs::write(folder.join("test.toml"), about).unwrap();
        let path = folder.join("test.sh");
        let script = format!("#!/bin/bash\nset -e\ncd \"$(dirname \"$0\")/..\"\n{script}\n");
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::create_dir(root.join(".lab")).unwrap();
    // `wob` looks for this file, to know the repository.
    fs::create_dir_all(root.join("tools/lab")).unwrap();
    fs::write(root.join("tools/lab/env.sh"), "").unwrap();
    dir
}

fn start(root: &Path, program: &str, args: &[&str]) -> Child {
    Command::new(program)
        .args(args)
        .current_dir(root)
        .env("LAB", root.join(".lab"))
        .env("PLACE", PLACE)
        // Only the places count here, and not the real VMs and disks of this computer.
        .envs([("WOB_COUNT_VMS", "0"), ("WOB_FREE_GB", "0")])
        .env_remove("WOB_PLACE")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn wob(root: &Path, test: &str) -> Child {
    start(root, env!("CARGO_BIN_EXE_wob"), &["test", test, "--once"])
}

/// Whether the file is there within `tenths` of a second.
fn appears(file: &Path, tenths: u32) -> bool {
    (0..tenths).any(|_| {
        sleep(Duration::from_millis(100));
        file.exists()
    })
}

#[test]
fn wob_waits_for_a_place_of_the_lab_scripts() {
    let dir = repository();
    let started = dir.path().join(".lab/started");
    let held = dir.path().join("held");
    let hold = format!("touch '{}'; exec sleep 60", held.display());
    let mut all = start(dir.path(), PLACE, &["--vms", "4", "sh", "-c", &hold]);
    assert!(appears(&held, 100));

    let mut test = wob(dir.path(), "holds");
    assert!(!appears(&started, 15), "wob started a fifth VM");
    all.kill().unwrap();
    all.wait().unwrap();
    assert!(appears(&started, 100), "wob did not get the free place");
    fs::remove_file(started).unwrap();
    assert!(test.wait().unwrap().success());
}

#[test]
fn a_lab_script_waits_for_a_place_of_wob() {
    let dir = repository();
    let started = dir.path().join(".lab/started");
    let mut test = wob(dir.path(), "holds");
    assert!(appears(&started, 100));

    let fifth = dir.path().join("fifth");
    let mut script = start(dir.path(), PLACE, &["touch", fifth.to_str().unwrap()]);
    assert!(!appears(&fifth, 15), "place.py started a fifth VM");
    fs::remove_file(started).unwrap();
    assert!(test.wait().unwrap().success());
    assert!(script.wait().unwrap().success());
    assert!(fifth.exists());
}

#[test]
fn status_shows_everyone_in_line() {
    let dir = repository();
    let started = dir.path().join(".lab/started");
    let mut test = wob(dir.path(), "holds");
    assert!(appears(&started, 100));

    // The second one has no turn yet.
    let mut line = [0, 1].map(|_| start(dir.path(), PLACE, &["true"]));
    let mut pids = line.each_ref().map(|script| u64::from(script.id()));
    pids.sort();
    let shown = || {
        let status = Command::new(env!("CARGO_BIN_EXE_wob"))
            .args(["status", "--json"])
            .current_dir(dir.path())
            .env("WOB_COUNT_VMS", "0")
            .output()
            .unwrap();
        let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
        assert_eq!(status["lanes_used"], 4, "{status}");
        let waiting = status["waiting"].as_array().unwrap().iter();
        let mut waiting: Vec<_> = waiting.map(|slot| slot["pid"].as_u64().unwrap()).collect();
        waiting.sort();
        waiting == pids
    };
    let both = (0..100).any(|_| {
        sleep(Duration::from_millis(50));
        shown()
    });
    let still = (0..10).all(|_| shown());
    fs::remove_file(started).unwrap();
    assert!(test.wait().unwrap().success());
    for script in &mut line {
        script.wait().unwrap();
    }
    assert!(both && still, "{both} {still}");
}

#[test]
fn wob_inside_a_script_with_a_place_stops_at_once() {
    let dir = repository();
    let wob = env!("CARGO_BIN_EXE_wob");
    let words = [PLACE, wob, "test", "holds", "--once"];
    let done = Command::new("timeout")
        .arg("10")
        .args(words)
        .current_dir(dir.path())
        .env("LAB", dir.path().join(".lab"))
        .envs([("WOB_COUNT_VMS", "0"), ("WOB_FREE_GB", "0")])
        .env_remove("WOB_PLACE")
        .output()
        .unwrap();
    assert_ne!(done.status.code(), Some(124), "it waited for its own place");
    assert!(!done.status.success());
    let said = [done.stdout, done.stderr].concat();
    assert!(String::from_utf8_lossy(&said).contains("without tools/lab/place.py"));
}

#[test]
fn a_vm_that_outlives_its_place_stops_nobody() {
    let dir = repository();
    let locks = dir.path().join(".lab/locks");
    fs::create_dir(&locks).unwrap();
    for (program, args) in [
        (env!("CARGO_BIN_EXE_wob"), ["test", "starts", "--once"]),
        (PLACE, [PLACE, "--", "true"]),
    ] {
        // With `--jobs 2`, a VM can use the place that the other test gives back.
        let _vms = [1, 2, 3, 4].map(|number| {
            let file = fs::File::create(locks.join(format!("lane-{number}-vm"))).unwrap();
            file.lock().unwrap();
            file
        });
        let mut script = start(dir.path(), program, &args);
        assert!(script.wait().unwrap().success(), "{program}");
    }
}

#[test]
fn a_script_inside_wob_uses_the_place_of_wob() {
    let dir = repository();
    // It has all 4 places, so another one would never come.
    let mut test = wob(dir.path(), "starts");
    assert!(appears(&dir.path().join(".lab/started"), 100));
    assert!(test.wait().unwrap().success());
}
