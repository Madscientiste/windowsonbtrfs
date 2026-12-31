use super::*;

/// They come after the common ones, and take their place.
pub const SCRIPTS: &[(&str, &str)] = &[
    (
        "tools/lab/vm.sh",
        // For a test with a `test.ps1`, `says.txt` has what it sends. The word STOP ends Windows, and LOSE loses a line.
        r#"mkdir -p "$RUN_DIR/out"; touch "$RUN_DIR/disk.qcow2"
echo "sha256 $(sha256sum <"$LAB/vms/$2/btrfs.sys")" >"$RUN_DIR/out/driver.txt"
[ -f "$3/plan.txt" ] || cp "$3/results.txt" "$RUN_DIR/out/"
n=0; echo "limit $RUN_TIMEOUT" >>"$RUN_DIR/serial.log"
while read -r name _; do
    while read -r line; do
        [ "$line" != STOP ] || { echo "error: Windows crashed"; exit 1; }
        [ "$line" != LOSE ] || { n=$((n + 1)); continue; }
        n=$((n + 1)); echo "WOB $n $name $line" >>"$RUN_DIR/serial.log"
    done <"$3/$name/says.txt"
done < <(cat "$3/plan.txt" 2>/dev/null)"#,
    ),
    ("tools/lab/guest/run-tests.ps1", ""),
];

#[test]
fn a_test_in_one_file_must_reach_its_end() {
    let repository = Repository::new();
    repository.write(
        "tests/a/test.toml",
        "summary = 'x'\nlayer = 'features'\nseconds = 20\n",
    );
    repository.write("tests/a/test.ps1", "");
    for (says, code, told) in [
        ("START A\nPASS one\nEND A 1 0\nDONE\n", 0, "PASS one"),
        ("START A\nFAIL two\nEND A 0 1\nDONE\n", 1, "FAIL two"),
        ("START A\nPASS one\nSTOP\n", 1, "Windows crashed"),
        (
            "START A\nLOSE\nPASS one\nEND A 1 0\nDONE\n",
            1,
            "a: unclear: a line",
        ),
    ] {
        repository.write("tests/a/says.txt", says);
        let _ = fs::remove_dir_all(repository.path().join(".lab/runs"));
        let (given, text) = repository.wob(&["test", "a", "--once"]);
        assert_eq!(given, Some(code), "{text}");
        assert_eq!(text.contains(told), code == 1, "{text}");
        let runs = fs::read_dir(repository.path().join(".lab/runs")).unwrap();
        let run = runs.last().unwrap().unwrap().path();
        let timeline = fs::read_to_string(run.join("timeline.jsonl")).unwrap();
        assert!(timeline.contains(told), "{timeline}");
        assert!(timeline.contains("limit 620s"), "{timeline}");
        assert!(!run.join("vm/disk.qcow2").exists());
    }
    let lost = "START A\nLOSE\nPASS no FAIL here\nNOTE a FAIL there\nEND A 1 0\nDONE\n";
    repository.write("tests/a/says.txt", lost);
    repository.write("system/driver/driver.c", "good\n");
    let (_, text) = repository.wob(&["prove", "a"]);
    assert!(text.contains("a: UNCLEAR"), "{text}");
}

#[test]
fn prove_says_why_a_test_in_one_file_is_unclear() {
    let repository = Repository::new();
    repository.write("tests/a/test.toml", "summary = 'x'\nlayer = 'features'\n");
    repository.write("tests/a/test.ps1", "");
    repository.write("tests/a/says.txt", "START A\nEND A 0 0\nDONE\n");
    repository.write("system/driver/driver.c", "good\n");
    let (code, text) = repository.wob(&["prove", "a"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("a: unclear: it checked nothing"), "{text}");
    for command in ["test", "prove"] {
        let (code, text) = repository.wob(&[command, "a", "--", "7", "9"]);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains("a takes one number after --"), "{text}");
    }
}
