use super::*;

/// The test passes only when its count in `.lab/tries` is this one or higher.
fn passes_at(repository: &Repository, name: &str, good: u32) {
    let about = "summary = \"A test\"\nlayer = \"damage\"\nargs = []\n";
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

/// The first run ends without a result, and the second one passes.
fn shaky(repository: &Repository, name: &str) {
    passes_at(repository, name, 2);
    let path = format!("tests/{name}/test.sh");
    let script = fs::read_to_string(repository.path().join(&path)).unwrap();
    repository.write(&path, &script.replace("broke", "broke, QEMU exit 124"));
}

#[test]
fn a_second_try_is_never_a_plain_pass() {
    let repository = Repository::new();
    shaky(&repository, "shaky");
    let (code, text) = repository.wob(&["test", "shaky"]);
    assert_eq!(code, Some(1), "{text}");
    let why = "no result: FAIL: shaky broke, QEMU exit 124";
    assert!(text.contains(why), "{text}");
    assert!(
        text.contains("0 passed, 1 passed only at the second try: shaky"),
        "{text}"
    );

    shaky(&repository, "once");
    let (code, text) = repository.wob(&["test", "once", "--once"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("0 passed, 1 without a result: once"),
        "{text}"
    );
}

#[test]
fn tests_that_run_side_by_side_are_all_told() {
    for jobs in ["1", "3"] {
        let repository = Repository::new();
        passes_at(&repository, "good", 1);
        shaky(&repository, "shaky");
        passes_at(&repository, "broken", 2);
        let (code, text) = repository.wob(&["test", "--layer", "damage", "--jobs", jobs]);
        assert_eq!(code, Some(1), "{text}");
        let sum = "1 passed, 1 failed: broken, 1 passed only at the second try: shaky";
        assert!(text.contains(sum), "{text}");
        // A clear failure gets no second try.
        assert_eq!(text.matches("FAIL: broken broke").count(), 1, "{text}");
        assert!(text.contains("test shaky again: passed"), "{text}");
    }
}

#[test]
fn only_the_quick_tests_run_side_by_side_by_themselves() {
    for (layer, passed) in [("quick", 2), ("damage", 1)] {
        let repository = Repository::new();
        for (name, other) in [("one", "two"), ("two", "one")] {
            passes_at(&repository, name, 1);
            let about = format!("summary = 'x'\nlayer = '{layer}'\n");
            repository.write(&format!("tests/{name}/test.toml"), &about);
            // It passes when the other test starts before this one ends.
            let script = format!(
                "#!/usr/bin/env bash\ntouch \"$LAB/{name}\"\n\
                 for _ in {{1..100}}; do [ ! -e \"$LAB/{other}\" ] || exit 0; sleep 0.05; done\nexit 1\n"
            );
            repository.write(&format!("tests/{name}/test.sh"), &script);
        }
        let (_, text) = repository.wob(&["test", "--layer", layer, "--once"]);
        assert!(
            text.contains(&format!("{layer}: {passed} passed")),
            "{text}"
        );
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
    assert!(text.ends_with("PASS  2 of 2 layers passed\n"), "{text}");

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
fn a_test_holds_a_place_for_each_of_its_vms() {
    let repository = Repository::new();
    let script = "tests/other/test.sh";
    let old = fs::read_to_string(repository.path().join(script)).unwrap();
    let count = r#"for n in 1 2 3 4; do flock -n "$LAB/locks/lane-$n" true || echo "$n" >>"$LAB/held"; done"#;
    repository.write(script, &format!("{old}\n{count}\n"));
    let about = "summary = \"A test\"\nlayer = \"features\"\nvms = 3\n";
    repository.write("tests/other/test.toml", about);
    repository.write("system/driver/driver.c", "good\n");
    for (command, runs) in [("test", 1), ("prove", 2)] {
        repository.write(".lab/held", "");
        // One job: `prove` prepares the VM of one side in the fourth place while it tests the other.
        let (_, text) = repository.wob(&[command, "other", "--jobs", "1"]);
        let held = fs::read_to_string(repository.path().join(".lab/held")).unwrap();
        assert_eq!(held.lines().count(), 3 * runs, "{command} {text}");
    }
}

#[test]
fn only_the_tests_of_my_changes_run() {
    let repository = Repository::new();
    let covers = "whole = [\"features\", \"damage\"]\nnothing = [\"docs/\"]\nunsure = []\n\
                  [core]\ntests = []\nfiles = []\n[tests]\n\"system/driver/driver.c\" = [\"fix\", \"last\"]\n";
    repository.write("tests/covers.toml", covers);
    passes_at(&repository, "last", 2);
    repository.git(&["add", "."]);
    repository.git(COMMIT);
    repository.git(&["update-ref", "refs/remotes/origin/dev", "HEAD"]);

    repository.write("docs/page.md", "new\n");
    let (code, text) = repository.wob(&["test", "--changed"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("nothing to test"), "{text}");

    repository.write("system/driver/driver.c", "worse\n");
    let (code, text) = repository.wob(&["test", "--changed", "--once", "--keep-going"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("again: tools/wob test fix --mine"), "{text}");
    // It takes no VM, so it would refuse --mine.
    assert!(text.contains("again: tools/wob test last\n"), "{text}");

    // The driver of the VM is bad, so this passes only with the changed one.
    repository.write("system/driver/driver.c", "good\n");
    let (code, text) = repository.wob(&["test", "--changed"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("features: 1 passed"), "{text}");
    assert!(!text.contains("test other"), "{text}");

    repository.write("system/driver/new.c", "new\n");
    let (code, text) = repository.wob(&["test", "--changed", "--dry-run"]);
    assert_eq!(code, Some(0), "{text}");
    let why = "no sure line in tests/covers.toml, so all of features, damage";
    assert!(text.contains(why), "{text}");
    assert!(text.contains("last") && !text.contains("passed"), "{text}");
    let (code, text) = repository.wob(&["test", "--changed", "--layer", "damage"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("fix: skipped, its layer"), "{text}");
    assert!(text.contains("damage: 1 passed"), "{text}");
}

#[test]
fn a_moved_file_counts_and_a_skipped_test_is_no_pass() {
    let repository = Repository::new();
    let covers = "whole = []\nnothing = [\"*.md\"]\nunsure = []\n[core]\ntests = []\nfiles = []\n\
                  [tests]\n\"tools/used.sh\" = [\"far\"]\n";
    repository.write("tests/covers.toml", covers);
    let about = "summary = \"A test\"\nlayer = \"damage\"\nneeds = \"a stick\"\n";
    repository.write("tests/far/test.toml", about);
    repository.write("tools/used.sh", "one\ntwo\nthree\n");
    repository.git(&["add", "."]);
    repository.git(COMMIT);
    repository.git(&["update-ref", "refs/remotes/origin/dev", "HEAD"]);

    repository.git(&["mv", "tools/used.sh", "tools/used.md"]);
    let (code, text) = repository.wob(&["test", "--changed"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("far: skipped, it needs a stick"), "{text}");
    assert!(text.contains("nothing ran, 1 test skipped"), "{text}");
}

#[test]
fn piped_jobs_do_not_interleave_failure_blocks() {
    let repository = Repository::new();
    let mode = fs::Permissions::from_mode(0o755);
    for i in 1..=4 {
        let name = format!("mix{i}");
        repository.write(
            &format!("tests/{name}/test.toml"),
            "summary = \"Mix\"\nlayer = \"damage\"\nargs = []\n",
        );
        // Barrier makes all 4 tests finish and flush 1500 lines at the same moment.
        let script = format!(
            "#!/usr/bin/env bash\nseq -f 'TAG={name} line %.0f' 1500\ntouch \"$LAB/at-{name}\"\nwhile [ \"$(ls \"$LAB\"/at-* 2>/dev/null | wc -l)\" -lt 4 ]; do sleep 0.01; done\nexit 1\n"
        );
        repository.write(&format!("tests/{name}/test.sh"), &script);
        fs::set_permissions(
            repository.path().join(format!("tests/{name}/test.sh")),
            mode.clone(),
        )
        .unwrap();
    }
    let (code, text) = repository.wob(&["test", "--layer", "damage", "--jobs", "4", "--once"]);
    assert_eq!(code, Some(1), "{text}");
    let mut current: Option<&str> = None;
    let mut seen = 0;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("test ")
            && let Some((name, _)) = rest.split_once(": FAILED")
        {
            assert!(
                current.is_none(),
                "nested failure block for {name} inside {current:?}"
            );
            current = Some(name);
            seen += 1;
        } else if let Some(name) = current {
            if line.starts_with("  again:") {
                current = None;
            } else if let Some(tag) = line.trim().strip_prefix("TAG=") {
                assert!(
                    tag.starts_with(&format!("{name} ")),
                    "interleaved line {line:?} inside block for {name}"
                );
            }
        }
    }
    assert_eq!(seen, 4, "expected 4 failure blocks in:\n{text}");
}

#[test]
fn same_test_named_twice_does_not_mix_output() {
    let repo = Repository::new();
    repo.write(
        "tests/dup/test.toml",
        "summary=\"x\"\nlayer=\"damage\"\nargs=[]\n",
    );
    let sh = "#!/usr/bin/env bash\ntag=\"pid-$$\"\necho \"before $tag\"\nsleep 0.3\necho \"FAIL: $tag\"\nexit 1\n";
    repo.write("tests/dup/test.sh", sh);
    fs::set_permissions(
        repo.path().join("tests/dup/test.sh"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let (code, text) = repo.wob(&["test", "dup", "dup", "--jobs", "2", "--once"]);
    assert_eq!(code, Some(1), "{text}");
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    for line in text.lines() {
        if line.starts_with("test dup: FAILED") {
            blocks.push(Vec::new());
        } else if let Some(cur) = blocks.last_mut()
            && (line.starts_with("  before ") || line.starts_with("  FAIL: "))
        {
            cur.push(line.trim());
        }
    }
    assert_eq!(blocks.len(), 2, "expected 2 failure blocks:\n{text}");
    for b in &blocks {
        assert_eq!(b.len(), 2, "block mixed or missing lines: {b:?}\n{text}");
        let tag = b[0].strip_prefix("before ").unwrap();
        assert_eq!(
            b[1],
            format!("FAIL: {tag}"),
            "block mixed two runs: {b:?}\n{text}"
        );
    }
    assert_ne!(
        blocks[0][0], blocks[1][0],
        "expected two distinct runs:\n{text}"
    );
}
