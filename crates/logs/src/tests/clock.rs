//! Linux can set the clock of the computer back, so a later start can show an earlier time.

use super::*;
use crate::boot_log::LoaderEnd;

const DONE: &str = "handed over to Windows";

fn ends(loader: Vec<LoaderStart>, events: Vec<Event>, running: bool) -> Vec<End> {
    let starts = put_together(loader, events, running);
    starts.into_iter().map(|s| s.end).collect()
}

/// Linux set the clock of the computer to UTC, so it went back one hour before Windows started again.
#[test]
fn a_clock_that_linux_set_back_mixes_nothing() {
    for last in ["left the menu", "linking files"] {
        let log = vec![
            loader(1, "14:03:21", DONE),
            loader(2, "14:30:00", last),
            loader(3, "13:50:00", DONE),
        ];
        let events = [
            begin("13:03:30"),
            vec![shutdown("13:10:00")],
            begin("12:50:10"),
        ]
        .concat();
        let ends = ends(log, events, true);
        assert!(
            matches!(ends[..], [End::Clean, End::InLoader(_), End::Running]),
            "{ends:?}"
        );
    }
}

/// Start 2 froze. Its clock went back to just before start 1, so both times fit the Windows of start 1.
#[test]
fn a_freeze_after_linux_set_the_clock_back_is_not_hidden() {
    let log = vec![
        loader(1, "19:00:00", DONE),
        loader(2, "18:58:30", "linking files"),
    ];
    let events = [begin("18:00:10"), vec![shutdown("18:30:00")]].concat();
    let froze = End::InLoader(LoaderEnd::During("linking files".into()));
    assert_eq!(ends(log, events, false), [End::Clean, froze]);
}
