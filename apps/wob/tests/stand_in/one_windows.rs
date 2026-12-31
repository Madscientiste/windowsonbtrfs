use super::*;

/// They come after the common ones, and take their place.
pub const SCRIPTS: &[(&str, &str)] = &[
    (
        "tools/lab/vm.sh",
        // For a test with a `test.ps1`, `says.txt` has what it sends. The word STOP ends Windows.
        r#"mkdir -p "$RUN_DIR/out"; touch "$RUN_DIR/disk.qcow2"
[ -f "$3/plan.txt" ] || { cp "$3/results.txt" "$RUN_DIR/out/"; exit; }
sed 's/ .*//' "$3/plan.txt" | tr '\n' ' ' >>"$LAB/shared"; echo >>"$LAB/shared"
n=0
while read -r name _; do
    while read -r line; do
        [ "$line" != STOP ] || { echo "error: Windows crashed"; exit 1; }
        n=$((n + 1)); echo "WOB $n $name $line" >>"$RUN_DIR/serial.log"
    done <"$3/$name/says.txt"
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
        let (given, text) = repository.wob(&["test", "a", "--once"]);
        assert_eq!(given, Some(code), "{text}");
        // The screen keeps quiet about a test that passed.
        assert_eq!(text.contains(told), code == 1, "{text}");
        let runs = fs::read_dir(repository.path().join(".lab/runs")).unwrap();
        let run = runs.last().unwrap().unwrap().path();
        let timeline = fs::read_to_string(run.join("timeline.jsonl")).unwrap();
        assert!(timeline.contains("tests: a"), "{timeline}");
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
