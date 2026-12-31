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

fn froze(number: u32, time: &str) -> LoaderStart {
    loader(number, time, "linking files")
}

fn frozen() -> End {
    End::InLoader(LoaderEnd::During("linking files".into()))
}

/// Start 2 froze. Its clock went back to just before start 1, so both times fit the Windows of start 1.
#[test]
fn a_freeze_after_linux_set_the_clock_back_is_not_hidden() {
    let log = vec![loader(1, "19:00:00", DONE), froze(2, "18:58:30")];
    let events = [begin("18:00:10"), vec![shutdown("18:30:00")]].concat();
    assert_eq!(ends(log, events, false), [End::Clean, frozen()]);

    // The same, and then Windows starts well.
    let log = vec![
        loader(1, "15:48:13", DONE),
        froze(2, "15:47:18"),
        loader(3, "15:50:15", DONE),
    ];
    let events = [
        begin("14:48:23"),
        vec![shutdown("14:49:00")],
        begin("14:50:25"),
    ]
    .concat();
    assert_eq!(
        ends(log, events, true),
        [End::Clean, frozen(), End::Running]
    );
}

#[test]
fn a_freeze_just_before_an_earlier_clock_does_not_take_the_windows_that_runs_now() {
    let log = vec![froze(1, "17:46:39"), loader(2, "17:46:26", DONE)];
    assert_eq!(ends(log, begin("16:46:56"), true), [frozen(), End::Running]);
}

/// Two starts handed over, and the newest one has no clock. It still belongs to the Windows that runs now.
#[test]
fn a_newest_start_without_a_clock_keeps_the_windows_that_runs_now() {
    let mut newest = loader(2, "14:04:00", DONE);
    newest.time = None;
    let log = |first| vec![first, newest.clone()];
    let freeze = log(froze(1, "14:03:21"));
    assert_eq!(
        ends(freeze, begin("13:04:10"), true),
        [frozen(), End::Running]
    );
    let silent = put_together(log(loader(1, "14:03:21", DONE)), begin("13:04:10"), true);
    assert!(silent[0].windows.is_none() && silent[1].windows.is_some());
}

/// Both times fit the Windows of start 1, and only one of the two can have started it.
#[test]
fn the_start_that_fits_best_gets_the_windows() {
    let first_has_it = |second| {
        let log = vec![loader(1, "19:00:00", DONE), second];
        let events = [begin("18:00:30"), vec![shutdown("18:30:00")]].concat();
        put_together(log, events, false)[0].windows.is_some()
    };
    // It handed over too, but its time is earlier.
    assert!(first_has_it(loader(2, "18:58:30", DONE)));
    // It froze, seconds after start 1 on the clock.
    assert!(first_has_it(froze(2, "19:00:12")));
}
