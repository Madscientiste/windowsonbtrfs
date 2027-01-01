use std::{thread, time::Duration};

use super::*;

const SILENT: &[(&str, &str)] = &[("WOB_SILENCE", "1")];

fn script(repository: &Repository, path: &str, text: &str) {
    repository.write(path, &format!("#!/usr/bin/env bash\n{text}\n"));
    let mode = fs::Permissions::from_mode(0o755);
    fs::set_permissions(repository.path().join(path), mode).unwrap();
}

fn pretend(repository: &Repository, name: &str, more: &str, text: &str) {
    let about = format!("summary = \"A test\"\nlayer = \"damage\"\nargs = []\n{more}");
    repository.write(&format!("tests/{name}/test.toml"), &about);
    script(repository, &format!("tests/{name}/test.sh"), text);
}

#[test]
fn a_silent_run_is_stopped_with_all_that_it_started() {
    let repository = Repository::new();
    // The program in the background has no parent, and keeps the output open.
    let hangs = r#"mkdir -p "$RUN_DIR"; touch "$RUN_DIR/disk.qcow2"; echo $$ >>"$LAB/pids"
(setsid sh -c 'echo $$ >>"$LAB/pids"; exec sleep 97' &)
sleep 0.2; printf 'step 7: \033[1mcopy\n\n' >"$RUN_DIR/serial.log"; sleep 98"#;
    pretend(&repository, "hangs", "", hangs);
    script(&repository, "tools/lab/vm.sh", hangs);
    for args in [&["test", "hangs", "--once"][..], &["try", "-cdir"]] {
        let (code, text) = repository.start(args, SILENT);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains(": NO RESULT in "), "{text}");
        let why = "no result: no sign of life for 1 s. Last step: step 7: copy. See ";
        let log = text.split(why).nth(1).expect(&text).lines().next().unwrap();
        assert!(Path::new(log).is_file(), "{log}");
        if args[0] == "test" {
            let last = "0 passed, 1 without a result: hangs\n";
            assert!(text.ends_with(last), "{text}");
        }
    }
    let pids = fs::read_to_string(repository.path().join(".lab/pids")).unwrap();
    assert_eq!(pids.lines().count(), 4);
    for pid in pids.lines() {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        assert!(status.is_empty() || status.contains("State:\tZ"));
    }
    for run in fs::read_dir(repository.path().join(".lab/runs")).unwrap() {
        assert!(!run.unwrap().path().join("disk.qcow2").exists());
    }
}

#[test]
fn a_test_that_works_waits_or_asks_for_time_is_not_stopped() {
    let repository = Repository::new();
    let works =
        r#"mkdir -p "$RUN_DIR"; for _ in {1..8}; do sleep 0.3; echo x >>"$RUN_DIR/job.img"; done"#;
    pretend(&repository, "works", "", works);
    pretend(&repository, "asks", "seconds = 3", "sleep 2.5");
    let places = [1, 2, 3, 4].map(|number| {
        let place = format!(".lab/locks/lane-{number}");
        repository.write(&place, "");
        let place = fs::File::open(repository.path().join(place)).unwrap();
        place.lock().unwrap();
        place
    });
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(2500));
        drop(places);
    });
    let (code, text) = repository.start(&["test", "asks", "works", "--jobs", "2"], SILENT);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("waiting"), "{text}");
    assert!(text.ends_with("PASS  2 passed\n"), "{text}");
}

/// The VM stops when `wob` asks it, and its script then brings what the job wrote.
#[test]
fn a_silent_vm_leaves_a_picture_and_its_results() {
    let vm = r#"mkdir -p "$RUN_DIR/out"; touch "$RUN_DIR/qmp.sock"; echo >>"$LAB/runs-made"
until [ -e "$RUN_DIR/quit" ]; do sleep 0.1; done; cp "$3/results.txt" "$RUN_DIR/out/"; echo "error: FAIL: it stopped"; exit 1"#;
    let qmp = r#"[ "$2" = quit ] && touch "$(dirname "$1")/quit" || echo picture >"$3""#;
    for (results, runs, sum) in [
        ("PASS  one", 2, "1 without a result: other"),
        ("FAIL  one", 1, "1 failed: other"),
    ] {
        let repository = Repository::new();
        script(&repository, "tools/lab/vm.sh", vm);
        script(&repository, "tools/lab/qmp.py", qmp);
        fs::remove_file(repository.path().join("tests/other/test.sh")).unwrap();
        repository.write("tests/other/job/results.txt", results);
        let (code, text) = repository.start(&["test", "other"], SILENT);
        assert_eq!(code, Some(1), "{text}");
        let told = format!("no sign of life for 1 s. Last step: {results}. See ");
        assert!(text.contains(&told) && text.contains(sum), "{text}");
        let picture = text.split(" and ").nth(1).unwrap().lines().next();
        assert_eq!(fs::read_to_string(picture.unwrap()).unwrap(), "picture\n");
        let made = fs::read_to_string(repository.path().join(".lab/runs-made")).unwrap();
        assert_eq!(made.lines().count(), runs, "{text}");
    }
}

#[test]
fn nothing_checked_is_no_pass() {
    let repository = Repository::new();
    fs::remove_file(repository.path().join("tests/other/test.sh")).unwrap();
    repository.write("tests/other/job/results.txt", "the job began\n");
    let (code, text) = repository.wob(&["test", "other", "--once"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("no result: it checked nothing"), "{text}");
    assert!(text.ends_with("1 without a result: other\n"), "{text}");

    let (code, text) = repository.wob(&["test", "--layer", "story"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.ends_with("story: no test ran\n"), "{text}");
}
