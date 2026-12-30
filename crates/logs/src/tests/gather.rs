use std::{fs, path::Path};

use crate::{gather::from_folder, starts::End};

fn boot_log(path: &Path) {
    let mut file = vec![b' '; 64 * 2048];
    (1..=64).for_each(|end| file[end * 2048 - 1] = b'\n');
    let block = b"=== start 1 ===\ntime: 2026-12-30 19:40:02\n   6.10 s  linking files\n";
    file[2048..2048 + block.len()].copy_from_slice(block);
    fs::write(path, file).unwrap();
}

#[test]
fn the_boot_log_alone_is_enough() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("boot.log");
    boot_log(&log);
    let all = from_folder(None, Some(&log)).unwrap();
    assert_eq!(all.starts.len(), 1);
    assert!(all.missing[0].contains("--windows"));
}

#[test]
fn a_windows_without_logs_says_what_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("boot.log");
    boot_log(&log);
    // Linux sees a difference between "Windows" and "windows".
    let logs = dir.path().join("windows/system32/WinEvt/Logs");
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(dir.path().join("Users/Marie")).unwrap();
    fs::write(logs.join("System.evtx"), [0; 100]).unwrap();
    for windows in [dir.path(), &dir.path().join("windows")] {
        let all = from_folder(Some(windows), Some(&log)).unwrap();
        assert_eq!(
            all.missing,
            [
                "System.evtx is damaged in 1 place, so some events are not here.",
                "Setup.evtx is not there."
            ]
        );
        assert_eq!(all.private.clean("Files of Marie"), "Files of (name)");
    }
}

#[test]
fn nothing_to_read_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("boot.log");
    assert!(
        from_folder(Some(dir.path()), None)
            .unwrap_err()
            .to_string()
            .contains("no Windows")
    );
    assert!(from_folder(None, Some(&missing)).is_err());
    fs::write(&missing, "nothing").unwrap();
    assert!(
        from_folder(None, Some(&missing))
            .unwrap_err()
            .to_string()
            .contains("no log")
    );
}

#[test]
fn a_damaged_block_after_the_last_start_leaves_a_doubt() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("boot.log");
    boot_log(&log);
    let mut bytes = fs::read(&log).unwrap();
    bytes[2 * 2048] = b'?';
    fs::write(&log, bytes).unwrap();
    let all = from_folder(None, Some(&log)).unwrap();
    assert_eq!(all.starts.last().unwrap().end, End::Damaged);
    assert_eq!(all.starts.len(), 2);
}

#[test]
fn a_huge_file_is_not_read_whole() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("boot.log");
    boot_log(&log);
    let file = fs::OpenOptions::new().write(true).open(&log).unwrap();
    file.set_len(1 << 40).unwrap();
    assert_eq!(from_folder(None, Some(&log)).unwrap().starts.len(), 1);
}
