use super::*;

/// They come after the common ones, and take their place.
pub const SCRIPTS: &[(&str, &str)] = &[
    (
        "tools/lab/vm.sh",
        // For a test with a `test.ps1`, `says.txt` has what it sends. When it shares, `shared.txt` comes first.
        // STOP ends Windows, FREEZE makes it silent, LOSE loses a line, and AGAIN counts from 1.
        // `says-after-a.txt` takes its place when the test "a" ran before it, on the bad driver only.
        r#"mkdir -p "$RUN_DIR/out"; touch "$RUN_DIR/disk.qcow2"
[ -e "$LAB/silent" ] || echo "sha256 $(sha256sum <"$LAB/vms/$2/btrfs.sys")" >"$RUN_DIR/out/driver.txt"
[ -f "$3/plan.txt" ] || { cp "$3/results.txt" "$RUN_DIR/out/"; exit; }
bad=; ! grep -q bad "$LAB/vms/$2/btrfs.sys" || bad=yes
sed 's/ .*//' "$3/plan.txt" | tr '\n' ' ' >>"$LAB/shared"; echo >>"$LAB/shared"
n=0; ran=
while read -r name _; do
    says="$3/$name/shared.txt"
    [ -e "$says" ] && [ "$(wc -l <"$3/plan.txt")" != 1 ] || says="$3/$name/says.txt"
    [ -z "$bad" ] || for one in $ran alone; do [ ! -f "$3/$name/says-after-$one.txt" ] || says="$3/$name/says-after-$one.txt"; done
    ran="$ran $name"
    while read -r line; do
        case "$line" in
            "") ;;
            STOP) echo "error: Windows crashed"; exit 1 ;;
            FREEZE) touch "$RUN_DIR/qmp.sock"; timeout 20 sh -c 'until [ -e "$1" ]; do sleep 0.1; done' - "$RUN_DIR/quit"; exit 1 ;;
            LOSE) n=$((n + 1)) ;;
            AGAIN) n=0 ;;
            *) n=$((n + 1)); echo "WOB $n $name $line" >>"$RUN_DIR/serial.log" ;;
        esac
    done <"$says"
done <"$3/plan.txt""#,
    ),
    ("tools/lab/guest/run-tests.ps1", ""),
    ("tools/lab/guest/try.ps1", ""),
    ("tools/lab/guest/words.ps1", ""),
    (
        "tools/lab/check-disk.sh",
        r#"[ ! -e "$LAB/broken-disk" ] || { echo "error: a bad block"; exit 1; }
[ ! -e "$LAB/broken-once" ] || { mv "$LAB/broken-once" "$LAB/broken-before"; echo "error: a bad block"; exit 1; }"#,
    ),
    ("tools/lab/qmp.py", r#"touch "$(dirname "$1")/quit""#),
];

const GOOD: &str = "START Change\nPASS one\nEND Change 1 0\nDONE 0";
const BAD: &str = "START Change\nFAIL two\nEND Change 0 1\nDONE 0";

#[test]
fn a_test_in_one_file_must_reach_its_end() {
    let repository = Repository::new();
    for (says, code, told) in [
        (GOOD, 0, "PASS one"),
        (BAD, 1, "FAIL two"),
        ("START Change\nPASS one\nSTOP", 1, "Windows crashed"),
        (
            "START Change\nLOSE\nPASS one\nEND Change 1 0\nDONE 0",
            1,
            "a: unclear: a line",
        ),
    ] {
        sharing(&repository, "a", says);
        let _ = fs::remove_dir_all(repository.path().join(".lab/runs"));
        let (given, text) = repository.wob(&["test", "a", "--once"]);
        assert_eq!(given, Some(code), "{text}");
        assert_eq!(text.contains(told), code == 1, "{text}");
        let runs = fs::read_dir(repository.path().join(".lab/runs")).unwrap();
        let run = runs.last().unwrap().unwrap().path();
        let timeline = fs::read_to_string(run.join("timeline.jsonl")).unwrap();
        assert!(timeline.contains(told), "{timeline}");
        assert!(!run.join("vm/disk.qcow2").exists());
    }
    let lost = "START A\nLOSE\nPASS no FAIL here\nNOTE a FAIL there\nEND A 1 0\nDONE 0\n";
    repository.write("tests/a/says.txt", lost);
    repository.write("system/driver/driver.c", "good\n");
    let (_, text) = repository.wob(&["prove", "a"]);
    assert!(text.contains("a: UNCLEAR"), "{text}");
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
    assert!(
        text.contains(r#"d: proven. before: "FAIL three""#),
        "{text}"
    );
    assert!(
        text.contains("it only fails beside other tests: FAIL two"),
        "{text}"
    );
    assert_eq!(shared(&repository), "a b c d; a; c; d; a b c d; ");
}

/// Each of these three tests is fine alone, and something went wrong when they ran together.
#[test]
fn trouble_of_a_shared_run_is_never_a_pass() {
    let again = format!("{GOOD}\nAGAIN\n{GOOD}");
    for (name, says, disk, told) in [
        (
            "b",
            BAD,
            false,
            "2 passed, 1 passed only at the second try: b",
        ),
        (
            "b",
            &GOOD.replace("PASS", "LOSE\nPASS"),
            false,
            "0 passed, 3 ",
        ),
        (
            "b",
            &GOOD.replace("PASS", "LOSE\nPASS"),
            true,
            "b: FAIL disk check: ",
        ),
        (
            "b",
            "START Change\nLOSE\nEND Change 0 1\nDONE 0",
            false,
            "0 passed, 3 ",
        ),
        ("a", "STOP", false, "0 passed, 3 "),
        ("c", &again, false, "Windows started again"),
        (
            "c",
            "",
            false,
            "2 passed, 1 passed only at the second try: c",
        ),
    ] {
        let repository = Repository::new();
        repository.write(".lab/vms/win11-btrfs/freeldr.ini", "");
        for name in ["a", "b", "c"] {
            sharing(&repository, name, GOOD);
        }
        repository.write(&format!("tests/{name}/shared.txt"), &format!("{says}\n"));
        if disk {
            repository.write(".lab/broken-once", "");
        }
        let (code, text) = repository.wob(&["test", "a", "b", "c", "--together"]);
        assert_eq!(code, Some(1), "{says}: {text}");
        assert!(text.contains(told), "{says}: {text}");
    }
}

#[test]
fn a_silent_windows_is_stopped() {
    let repository = Repository::new();
    sharing(&repository, "a", "START Change\nFREEZE");
    let silent = [("WOB_SILENCE", "1")];
    let (code, text) = repository.start(&["test", "a", "--once"], &silent);
    assert_eq!(code, Some(1), "{text}");
    let why = "no sign of life for 1 s.";
    assert!(text.contains(why), "{text}");
    // It is no proof of a bug either, and neither is what Windows left behind.
    repository.write("system/driver/driver.c", "good\n");
    let (_, text) = repository.start(&["prove", "a"], &silent);
    assert!(text.contains(why) && text.contains("a: UNCLEAR"), "{text}");
    for left in ["FAIL left behind: app X is new\nDONE 1", "DONE 1"] {
        sharing(&repository, "a", &GOOD.replace("DONE 0", left));
        assert_eq!(repository.wob(&["test", "a"]).0, Some(1));
        let (_, text) = repository.wob(&["prove", "a"]);
        assert!(text.contains("a: UNCLEAR"), "{text}");
    }
}

#[test]
fn prove_says_why_a_test_in_one_file_is_unclear() {
    let repository = Repository::new();
    sharing(&repository, "a", "START Change\nEND Change 0 0\nDONE 0");
    repository.write("system/driver/driver.c", "good\n");
    let (code, text) = repository.wob(&["prove", "a"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("unclear: it checked nothing"), "{text}");
    for command in ["test", "prove"] {
        let (code, text) = repository.wob(&[command, "a", "--", "7", "9"]);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains("a takes one number after --"), "{text}");
    }
}

#[test]
fn prove_takes_no_answer_from_an_unclear_shared_run() {
    let repository = Repository::new();
    for name in ["a", "b"] {
        sharing(&repository, name, GOOD);
    }
    repository.write("tests/a/says-after-alone.txt", &format!("{BAD}\n"));
    let lost = format!("{}\n", GOOD.replace("PASS", "LOSE\nPASS"));
    repository.write("tests/b/says-after-a.txt", &lost);
    repository.write("system/driver/driver.c", "good\n");
    let (code, text) = repository.wob(&["prove", "a", "b", "--together", "--jobs", "1"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("a: proven"), "{text}");
    assert!(text.contains("b: UNCLEAR"), "{text}");

    // `last` goes after the others, and those keep my order.
    shared(&repository);
    let last = "summary = 'x'\nlayer = 'features'\nlast = 'why'\n";
    repository.write("tests/a/test.toml", last);
    sharing(&repository, "c", GOOD);
    let all = ["prove", "c", "a", "b", "--together", "--jobs", "1"];
    repository.wob(&all);
    let order = shared(&repository);
    assert!(order.starts_with("c b a; "), "{order}");
    assert!(order.ends_with("c b a; "), "{order}");

    // Without the name of its driver, a shared run is no answer either.
    repository.write(".lab/silent", "");
    let (_, text) = repository.wob(&all);
    assert!(text.contains("c: UNCLEAR"), "{text}");
}

/// Each line of the script is one start of Windows: what it asks for at the end.
const TRY: &str = r#"#!/usr/bin/env bash
set -e
vm="$2"; [ "$1" = again ] || { vm="$RUN_DIR"; mkdir -p "$vm/out"; cp -r "$3" "$vm/job"; }
echo x >>"$vm/starts"; n="$(wc -l <"$vm/starts")"
sleep 0.2 # the words of the start before must be gone
[ ! -e "$vm/quit" ]
asks="$(tail -c +4 "$vm/job/script.ps1" | sed -n "$n p")"
echo "start $n: $asks, with $(cat "$vm/job/notes.txt")" >>"$vm/out/output.txt"
case "$asks" in
    NOTHING) exit ;;
    CRASH) exit 1 ;;
    FAIL*) echo "$asks" >>"$vm/out/output.txt"; asks=END ;;
esac
printf 'BdsDxe\n\nWOB TRY %s\n' "${asks:-HIBERNATE}" >"$vm/serial.log"
[ "$asks" = CUT-POWER ] || exit 0
timeout 10 sh -c 'until [ -e "$1" ]; do sleep 0.05; done' - "$vm/quit" || echo "FAIL nobody cut the power" >>"$vm/out/output.txt"
rm -f "$vm/quit"
"#;

#[test]
fn a_try_can_start_windows_more_than_once() {
    let repository = Repository::new();
    repository.write("tools/lab/vm.sh", TRY);
    repository.write("notes.txt", "a note");
    let tries = |script: &str, more: &[&str]| {
        repository.write("try.ps1", script);
        repository.wob(&[&["try", "try.ps1", "--with", "notes.txt"], more].concat())
    };
    let (code, text) = tries("CUT-POWER\nHIBERNATE\nEND\n", &["--out", "kept"]);
    assert_eq!(code, Some(0), "{text}");
    let said = "start 1: CUT-POWER, with a note\nstart 2: HIBERNATE, with a note\nstart 3: END, with a note";
    assert!(text.contains(said), "{text}");
    let kept = repository.path().join("kept/output.txt");
    assert_eq!(fs::read_to_string(kept).unwrap().trim(), said);

    let (code, text) = tries("END\n", &["--out", "kept"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("kept exists already"), "{text}");
    for (script, code, told) in [
        ("CUT-POWER\nFAIL one\n", 1, "FAIL one"),
        ("CUT-POWER\nCRASH\n", 1, "start 2: CRASH"),
        ("NOTHING\n", 2, "Windows stopped before the script ended"),
        ("", 2, "more than 20 starts"),
    ] {
        let (given, text) = tries(script, &[]);
        assert_eq!(given, Some(code), "{text}");
        assert!(text.contains(told), "{text}");
    }
    let (code, text) = tries("END\n", &["--with", "tools/lab/guest/words.ps1"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("has a words.ps1 of its own"), "{text}");
}
