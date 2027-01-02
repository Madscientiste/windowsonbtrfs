use std::{fs, path::Path, process::Command};

#[test]
fn a_saved_report_is_in_words_also_with_json() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("saved-report");
    let _ = fs::remove_dir_all(&dir);
    let logs = dir.join("Windows/System32/winevt/Logs");
    fs::create_dir_all(&logs).unwrap();
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/logs/samples/crash-ntfs.evtx");
    fs::copy(sample, logs.join("System.evtx")).unwrap();

    let report = dir.join("report.txt");
    let said = Command::new(env!("CARGO_BIN_EXE_wob-logs"))
        .arg("--json")
        .arg("--windows")
        .arg(&dir)
        .arg("--save")
        .arg(&report)
        .output()
        .unwrap();
    assert!(
        said.status.success(),
        "{}",
        String::from_utf8_lossy(&said.stderr)
    );
    // WoB Manager reads the one, and a person the other.
    assert!(said.stdout.starts_with(b"{\"answer\":"));
    let saved = fs::read_to_string(&report).unwrap();
    assert!(
        !saved.contains('{') && saved.contains("CRITICAL_PROCESS_DIED"),
        "{saved}"
    );
}
