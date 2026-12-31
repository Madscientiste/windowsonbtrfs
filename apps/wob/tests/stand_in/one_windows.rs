use super::*;

/// They come after the common ones, and take their place.
pub const SCRIPTS: &[(&str, &str)] = &[
    (
        "tools/lab/vm.sh",
        // For a test with a `test.ps1`, `says.txt` has what it sends. The word STOP ends Windows.
        // `says-after-a.txt` takes its place when the test "a" ran before it, on the bad driver only.
        r#"mkdir -p "$RUN_DIR/out"; touch "$RUN_DIR/disk.qcow2"
[ -f "$3/plan.txt" ] || { cp "$3/results.txt" "$RUN_DIR/out/"; exit; }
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
    ("tools/lab/guest/run-tests.ps1", ""),
    (
        "tools/lab/check-disk.sh",
        r#"[ ! -e "$LAB/broken-disk" ] || { echo "error: a bad block"; exit 1; }"#,
    ),
];

const GOOD: &str = "START Change\nPASS one\nEND Change 1 0\nDONE";
const BAD: &str = "START Change\nFAIL two\nEND Change 0 1\nDONE";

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

fn sharing(repository: &Repository, name: &str, says: &str) {
    let about = "summary = \"A test\"\nlayer = \"features\"\n";
    repository.write(&format!("tests/{name}/test.toml"), about);
    repository.write(&format!("tests/{name}/test.ps1"), "");
    repository.write(&format!("tests/{name}/says.txt"), &format!("{says}\n"));
}

/// Which tests ran in each Windows.
fn shared(repository: &Repository) -> String {
    let file = repository.path().join(".lab/shared");
    let text = fs::read_to_string(&file).unwrap_or_default();
    fs::write(file, "").unwrap();
    text.replace(" \n", "; ")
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
    let log = text
        .split(['(', ')'])
        .find_map(|part| part.strip_prefix("log: "));
    let log = fs::read_to_string(log.unwrap()).unwrap();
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
