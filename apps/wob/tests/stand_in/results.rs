use super::*;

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

/// The old Windows stopped before the check that is known to fail.
#[test]
fn a_known_check_that_never_ran_is_no_proof() {
    let repository = Repository::new();
    let change = |path: &str, line: &str| {
        let old = fs::read_to_string(repository.path().join(path)).unwrap();
        repository.write(path, &format!("{old}{line}\n"));
    };
    change("tools/lab/swap-driver.sh", r#"touch "$vm/freeldr.ini""#);
    let stops = r#"vm="$LAB/vms/$2"; mkdir -p "$RUN_DIR/out"; echo "sha256 $(sha256sum <"$vm/btrfs.sys")" >"$RUN_DIR/out/driver.txt"
grep -q good "$vm/btrfs.sys" || { echo "error: the job never finished"; exit 1; }
cp "$3/results.txt" "$RUN_DIR/out/""#;
    repository.write(
        "tools/lab/vm.sh",
        &format!("#!/usr/bin/env bash\n{stops}\n"),
    );
    let about = "summary = \"A test\"\nlayer = \"features\"\n[[known]]\ncheck = \"two\"\n";
    let about = format!("{about}says = \"it broke\"\npage = \"docs/why.md\"\n");
    repository.write("tests/job/test.toml", &about);
    repository.write("tests/job/job/results.txt", "FAIL  two  it broke\n");
    repository.write("docs/why.md", "");
    repository.git(&["add", "."]);
    repository.git(COMMIT);
    repository.git(&["update-ref", "refs/remotes/origin/dev", "HEAD"]);
    repository.write("system/driver/driver.c", "good\n");
    let (code, text) = repository.wob(&["prove", "job"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("job: UNCLEAR"), "{text}");
    assert!(text.contains("the job never finished"), "{text}");
}

#[test]
fn status_shows_how_each_run_ended() {
    let repo = Repository::new();
    repo.write(".lab/logs/1700000000-1-test-killed.log", "PASS ok\n");
    repo.write(".lab/logs/1700000001-2-test-live.log", "working\n");
    let locks = repo.path().join(".lab/locks");
    fs::create_dir_all(&locks).unwrap();
    let screen = fs::File::create(locks.join("screen-2")).unwrap();
    screen.try_lock().unwrap();
    let mode = fs::Permissions::from_mode(0o755);
    for (n, sh) in [
        ("ok-err", "echo 'error: ok'"),
        ("qfail", "echo 'x: 42 Killed sleep'; exit 1"),
    ] {
        repo.write(
            &format!("tests/{n}/test.toml"),
            "summary=\"x\"\nlayer=\"quick\"\nargs=[]\n",
        );
        let p = format!("tests/{n}/test.sh");
        repo.write(&p, &format!("#!/usr/bin/env bash\n{sh}\n"));
        fs::set_permissions(repo.path().join(p), mode.clone()).unwrap();
    }
    assert_eq!(repo.wob(&["test", "ok-err"]).0, Some(0));
    // It starts no VM, so the killed program is no trouble of the lab.
    let (_, text) = repo.wob(&["test", "qfail"]);
    assert!(text.ends_with("0 passed, 1 failed: qfail\n"), "{text}");
    let (code, json) = repo.wob(&["status", "--json"]);
    assert_eq!(code, Some(0), "{json}");
    let v: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
    let runs = v["runs"].as_array().unwrap();
    let st = |t: &str| {
        runs.iter()
            .find(|r| r["task"] == t)
            .and_then(|r| r["state"].as_str())
    };
    assert_eq!(
        [
            st("test ok-err"),
            st("test qfail"),
            st("test live"),
            st("test killed")
        ],
        [Some("pass"), Some("fail"), Some("running"), Some("unknown")],
        "{json}"
    );
}

#[test]
fn ctrl_c_does_not_hide_a_failure_on_tty() {
    let repo = Repository::new();
    let mode = fs::Permissions::from_mode(0o755);
    repo.write(
        "tests/slowfail/test.toml",
        "summary = \"x\"\nlayer = \"quick\"\nargs = []\n",
    );
    repo.write(
        "tests/slowfail/test.sh",
        "#!/usr/bin/env bash\necho 'error: FAIL: real failure before stop'\ntouch \"$LAB/failed\"\nsleep 60\n",
    );
    fs::set_permissions(repo.path().join("tests/slowfail/test.sh"), mode).unwrap();
    let bin = env!("CARGO_BIN_EXE_wob");
    let cmd = format!(
        "'{bin}' test slowfail --once & p=$!; until [ -e .lab/failed ]; do sleep 0.1; done; sleep 0.2; kill -INT $p; wait $p"
    );
    let out = Command::new("script")
        .args(["-qec", &cmd, "/dev/null"])
        .current_dir(repo.path())
        .env("TERM", "xterm-256color")
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("[FAIL]  test slowfail")
            && text.contains("real failure before stop")
            && text.contains("again  tools/wob test slowfail"),
        "Ctrl+C hid the failure block: {text:?}"
    );
    assert!(
        !text.contains("[SKIP]"),
        "Ctrl+C turned failure into SKIP: {text:?}"
    );
}

#[test]
fn help_for_a_program_that_reads_no_more_is_no_crash() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut wob = Command::new(env!("CARGO_BIN_EXE_wob"));
    let done = wob.arg("--help").stdout(writer).output().unwrap();
    let error = String::from_utf8_lossy(&done.stderr);
    assert_eq!((done.status.code(), &*error), (Some(0), ""));
}

#[test]
fn a_word_that_is_not_utf_8_is_refused() {
    let word = std::os::unix::ffi::OsStrExt::from_bytes(b"\xff");
    for args in [&["test".as_ref(), word][..], &[word]] {
        let args: &[&std::ffi::OsStr] = args;
        let mut wob = Command::new(env!("CARGO_BIN_EXE_wob"));
        let done = wob.args(args).output().unwrap();
        let error = String::from_utf8_lossy(&done.stderr);
        assert_eq!(done.status.code(), Some(2), "{error}");
        assert!(error.starts_with("error: "), "{error}");
    }
}
