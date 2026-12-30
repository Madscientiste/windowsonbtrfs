//! Event logs that a real Windows 11 wrote in a lab VM. samples/README.md says how they were made.

use std::path::{Path, PathBuf};

use jiff::tz::TimeZone;

use super::put_together;
use crate::{
    boot_log::{self, LoaderEnd},
    event,
    privacy::Private,
    report::{Outcome, Report, report},
    starts::End,
};

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join(name)
}

fn made(path: &Path) -> Report {
    let log = event::read(path).unwrap();
    let mut private = Private::default();
    log.computers.iter().for_each(|name| private.add(name));
    private.learn(&log.events);
    let starts = put_together(vec![], log.events, true);
    report(&starts, vec![], None, &TimeZone::UTC, &private)
}

#[test]
fn a_blue_screen_on_ntfs_has_its_code() {
    let report = made(&sample("crash-ntfs.evtx"));
    assert_eq!(
        report.answer,
        "Windows crashed some time after 20:01 on 30 December: 0xEF (CRITICAL_PROCESS_DIED). \
         The last start went well, and Windows runs now."
    );
    assert_eq!(report.starts[1].crash_parameters.len(), 4);
}

#[test]
fn the_same_blue_screen_on_btrfs_has_none() {
    let report = made(&sample("crash-btrfs.evtx"));
    assert!(!report.sure && report.note.as_ref().unwrap().contains("a blue screen"));
    let crashed = &report.starts[1];
    assert_eq!(crashed.outcome, Outcome::Stopped);
    let texts: Vec<_> = crashed.problems.iter().map(|p| p.text.as_str()).collect();
    assert!(
        texts.contains(&"Disk 2 did not answer in time, and Windows tried again"),
        "{texts:?}"
    );
    assert!(
        crashed
            .changes
            .iter()
            .any(|c| c.text == "Driver: WOB missing driver")
    );
    let next = &report.starts[0].problems;
    assert!(
        next.iter()
            .any(|p| p.text == "wobmissing did not start: its file is missing (error 2)")
    );
}

#[test]
fn the_name_of_the_computer_stays_out() {
    for name in ["crash-ntfs.evtx", "crash-btrfs.evtx"] {
        assert!(!event::read(&sample(name)).unwrap().computers.is_empty());
        let json = serde_json::to_string(&made(&sample(name)))
            .unwrap()
            .to_lowercase();
        assert!(
            !json.contains("lab-vm") && !json.contains("s-1-5-21"),
            "{json}"
        );
    }
}

#[test]
fn damaged_logs_give_what_is_left() {
    let good = std::fs::read(sample("crash-ntfs.evtx")).unwrap();
    let all = event::read(&sample("crash-ntfs.evtx"))
        .unwrap()
        .events
        .len();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("System.evtx");
    let count = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        made(&path);
        event::read(&path).unwrap().events.len()
    };
    // Without the first 4 KB, no event is lost.
    let mut headless = good.clone();
    headless[..4096].fill(0);
    assert_eq!(count(&headless), all);
    for size in (0..good.len()).step_by(3001) {
        assert!(count(&good[..size]) <= all);
    }
    for hole in (4096..good.len() - 600).step_by(2003) {
        let mut bytes = good.clone();
        bytes[hole..hole + 600].fill(0xff);
        assert!(count(&bytes) <= all);
    }
    let mut middle = good;
    middle[20_000..20_400].fill(0xff);
    let left = count(&middle);
    assert!(left > 0 && left < all, "{left} of {all}");
}

#[test]
fn a_real_log_of_the_loader_is_read_whole() {
    let bytes = std::fs::read(sample("boot.log")).unwrap();
    let log = boot_log::parse(&bytes);
    assert_eq!((log.starts.len(), log.damaged), (4, 0));
    for start in &log.starts {
        assert_eq!((start.end(), start.steps.len()), (LoaderEnd::HandedOver, 8));
        assert!(!start.cut && start.time.is_some());
        assert_eq!(start.secure_boot.as_deref(), Some("on"));
    }

    // The same bytes when the power goes in the middle of the last line: the rest is still empty.
    let mut cut = bytes;
    let end = 4 * 2048 + cut[4 * 2048..].trim_ascii_end().len();
    cut[end - 5..=end].fill(b' ');
    let start = boot_log::parse(&cut).starts.pop().unwrap();
    assert!(start.cut && start.end() == LoaderEnd::Unknown, "{start:?}");
}

/// Windows hibernated in start 1, and Linux changed its disk. Start 2 should wake it, and start 3 was a fresh one.
#[test]
fn a_real_refused_wake_up_is_no_failure() {
    let log = boot_log::parse(&std::fs::read(sample("boot.log")).unwrap());
    let events = event::read(&sample("refused-wake.evtx")).unwrap().events;
    let starts = put_together(log.starts, events, true);
    let last: Vec<_> = starts
        .iter()
        .rev()
        .take(4)
        .map(|s| (&s.end, s.loader.is_some()))
        .collect();
    assert!(matches!(last[1].0, End::Cut { .. }));
    assert_eq!(last[0], (&End::Running, true));
    assert_eq!(
        last[2..],
        [(&End::DidNotWake, true), (&End::DidNotWake, true)]
    );
}
