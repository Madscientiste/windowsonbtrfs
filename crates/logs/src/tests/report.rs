use jiff::tz::TimeZone;

use super::*;
use crate::{
    privacy::Private,
    report::{Outcome, Report, report},
};

const DONE: &str = "handed over to Windows";
const RUNS: &str = "The last start went well, and Windows runs now.";

fn made(loader: Vec<LoaderStart>, events: Vec<Event>, running: bool) -> Report {
    let starts = put_together(loader, events, running);
    report(
        &starts,
        vec![],
        None,
        &TimeZone::fixed(jiff::tz::offset(1)),
        &Private::default(),
    )
}

fn good_start() -> Vec<Event> {
    [begin("13:03:30"), vec![shutdown("13:10:00")]].concat()
}

fn after(code: &str, button: &str) -> Vec<Event> {
    let mut events = begin("13:20:10");
    let data = [("BugcheckCode", code), ("PowerButtonTimestamp", button)];
    events.push(event("13:20:12", POWER, 41, &data));
    [
        begin("13:03:30"),
        vec![event("13:12:00", "disk", 7, &[])],
        events,
    ]
    .concat()
}

/// The answer when the last start of the loader ended with this step.
fn loader_answer(last: &str) -> Report {
    made(
        vec![loader(1, "14:03:21", DONE), loader(2, "19:40:02", last)],
        good_start(),
        false,
    )
}

#[test]
fn a_loader_that_did_not_finish() {
    let report = loader_answer("linking files");
    assert_eq!(
        report.answer,
        "The last start stopped in the boot loader, at the step: linking files."
    );
    assert!(!report.sure && report.note.unwrap().contains("do not say which"));
    let report = loader_answer("still busy with: linking file 47, btrfs.sys, to ntoskrnl.exe");
    assert_eq!(
        report.answer,
        "The last start froze in the boot loader, which was busy with: linking file 47, btrfs.sys, to ntoskrnl.exe."
    );
    assert_eq!(
        loader_answer("stopped: no disk.").answer,
        "The last start ended in our boot loader, with this message: no disk."
    );
}

#[test]
fn ends_that_are_no_failure_or_not_known() {
    let report = loader_answer("log pauses here: the block is full");
    assert_eq!(
        report.answer,
        "The last start stopped in the boot loader, but its log does not say where."
    );
    assert!(!report.sure);
    let report = loader_answer(DONE);
    assert!(
        report.answer.starts_with(
            "Our boot loader started Windows on 30 December at 19:40, but Windows wrote"
        )
    );
    assert!(!report.sure);
}

#[test]
fn a_crash_is_told_after_windows_runs_again() {
    let report = made(vec![], after("126", "0"), true);
    assert_eq!(
        report.answer,
        "Windows crashed some time after 14:12 on 30 December: 0x7E (SYSTEM_THREAD_EXCEPTION_NOT_HANDLED). \
         The last start went well, and Windows runs now."
    );
    assert_eq!(report.about, Some(1));
    assert!(report.note.unwrap().contains("not the driver"));
    let report = made(vec![], after("4660", "0"), true);
    assert!(report.answer.contains(": 0x1234."));
}

#[test]
fn a_power_loss_gets_no_made_up_cause() {
    let report = made(both(), after("0", "0"), true);
    let text = "Windows stopped without a shutdown some time after 14:12 on 30 December.";
    assert!(report.answer.starts_with(text), "{report:?}");
    assert!(!report.sure && report.note.unwrap().contains("a blue screen"));
    let report = made(both(), after("0", "134111111111111111"), true);
    let text = format!("{text} Somebody pressed the power button.");
    assert!(report.answer.starts_with(&text) && report.sure);
}

/// Two starts that the loader saw too.
fn both() -> Vec<LoaderStart> {
    vec![loader(1, "14:03:21", DONE), loader(2, "14:20:02", DONE)]
}

#[test]
fn a_good_start_with_and_without_problems() {
    let report = made(both(), [good_start(), begin("13:20:10")].concat(), true);
    assert_eq!(report.answer, RUNS);
    assert!(report.sure && report.outcome == Outcome::Good);
    let bad = event("13:21:00", "disk", 7, &[]);
    let events = [good_start(), begin("13:20:10"), vec![bad.clone()]].concat();
    assert_eq!(
        made(both(), events, true).answer,
        format!("{RUNS} But Windows reported 1 problem.")
    );
    // The good start before had it too.
    let first = [begin("13:03:30"), vec![bad.clone(), shutdown("13:10:00")]].concat();
    let report = made(both(), [first, begin("13:20:10"), vec![bad]].concat(), true);
    assert_eq!(report.answer, RUNS);
    assert!(report.starts[0].problems[0].usual);
}

#[test]
fn without_the_loaders_log_nothing_is_called_good() {
    let two = || [good_start(), begin("13:20:10")].concat();
    let gap = vec![loader(1, "14:03:21", DONE), loader(3, "14:20:02", DONE)];
    let no_other = vec![loader(7, "14:20:02", DONE)];
    let menu = vec![
        loader(1, "14:03:21", DONE),
        loader(3, "15:02:00", "left the menu"),
    ];
    for (log, events, running) in [
        (vec![], two(), true),
        (vec![], good_start(), false),
        (gap, two(), true),
        (no_other, two(), true),
        (menu, good_start(), false),
    ] {
        let help = log.is_empty();
        let starts = put_together(log, events, running);
        let seen = |ago| report(&starts, vec![], ago, &TimeZone::UTC, &Private::default());
        // The newest one that tried Windows has the same doubt, also when somebody asks for it by its number.
        let about = seen(None).about;
        for report in [seen(None), seen(about)] {
            assert!(
                !report.sure && report.outcome == Outcome::Unknown,
                "{report:?}"
            );
            let entry = &report.starts[about.unwrap()];
            assert!(!entry.sure && entry.outcome == Outcome::Unknown);
            let note = report.note.unwrap();
            assert!(note.contains("another start can have failed without a trace"));
            assert_eq!(note.contains("--boot-log FILE"), help);
        }
    }
}

#[test]
fn a_failure_after_a_shutdown_names_both_starts_that_can_have_it() {
    let events = |code| {
        let told = event("13:20:12", POWER, 41, &[("BugcheckCode", code)]);
        [good_start(), begin("13:20:10"), vec![told]].concat()
    };
    let report = made(vec![], events("123"), true);
    let text = "Windows crashed at the end of its shutdown on 30 December at 14:10, or in a later start: 0x7B";
    assert!(
        report.answer.starts_with(text) && !report.sure,
        "{report:?}"
    );
    let report = made(vec![], events("0"), true);
    let text = "Windows began to shut down on 30 December at 14:10. That did not finish, or a later start failed.";
    assert!(
        report.answer.starts_with(text) && !report.sure,
        "{report:?}"
    );
    // The doubt about the missing log is told once.
    assert_eq!(report.note.unwrap().matches("--boot-log").count(), 1);

    let report = made(both(), events("0"), true);
    let text = "Windows began to shut down on 30 December at 14:10, but it did not finish.";
    assert!(report.answer.starts_with(text), "{report:?}");
    assert!(made(both(), events("123"), true).sure);
}

#[test]
fn one_chosen_start_and_no_start_at_all() {
    let starts = put_together(vec![], [good_start(), begin("13:20:10")].concat(), true);
    let report = |starts, ago| report(starts, vec![], ago, &TimeZone::UTC, &Private::default());
    let first = report(&starts, Some(1));
    assert_eq!(
        first.answer,
        "The start on 30 December at 13:03 went well, and Windows shut down on 30 December at 13:10."
    );
    assert_eq!(
        report(&[], None).answer,
        "We found no start of this computer in the logs."
    );
}
