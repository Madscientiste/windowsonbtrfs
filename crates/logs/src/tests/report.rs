use jiff::tz::TimeZone;

use super::*;
use crate::{
    privacy::Private,
    report::{Outcome, Report, report},
};

const DONE: &str = "handed over to Windows";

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
        vec![loader(57, "14:03:21", DONE), loader(58, "19:40:02", last)],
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
        "Our boot loader gave up: no disk."
    );
}

#[test]
fn ends_that_are_no_failure_or_not_known() {
    let report = loader_answer("waiting for a choice");
    assert_eq!(
        report.answer,
        "The last start ended in the boot menu. That is no failure."
    );
    assert_eq!(report.starts[0].outcome, Outcome::Menu);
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
        "The last start went well, but the one before did not. \
         Windows crashed on 30 December at 14:12: 0x7E (SYSTEM_THREAD_EXCEPTION_NOT_HANDLED)."
    );
    assert_eq!(report.about, Some(1));
    assert!(report.note.unwrap().contains("not the driver"));
    let report = made(vec![], after("4660", "0"), true);
    assert!(report.answer.ends_with("0x1234."));
}

#[test]
fn a_power_loss_gets_no_made_up_cause() {
    let report = made(vec![], after("0", "0"), true);
    assert!(
        report
            .answer
            .ends_with("Windows stopped without a shutdown on 30 December at 14:12.")
    );
    assert!(!report.sure && report.note.unwrap().contains("a blue screen"));
    let report = made(vec![], after("0", "134111111111111111"), true);
    assert!(
        report
            .answer
            .ends_with("somebody pressed the power button.")
            && report.sure
    );
}

#[test]
fn a_good_start_with_and_without_problems() {
    let report = made(vec![], [good_start(), begin("13:20:10")].concat(), true);
    assert_eq!(report.answer, "Nothing went wrong in the last start.");
    let bad = event("13:21:00", "disk", 7, &[]);
    let report = made(
        vec![],
        [good_start(), begin("13:20:10"), vec![bad.clone()]].concat(),
        true,
    );
    assert_eq!(
        report.answer,
        "The last start went well, but Windows reported 1 problem."
    );
    // The good start before had it too.
    let first = [begin("13:03:30"), vec![bad.clone(), shutdown("13:10:00")]].concat();
    let again = Event {
        time: at("13:21:00"),
        ..bad
    };
    let report = made(
        vec![],
        [first, begin("13:20:10"), vec![again]].concat(),
        true,
    );
    assert_eq!(report.answer, "Nothing went wrong in the last start.");
    assert!(report.starts[0].problems[0].usual);
}

#[test]
fn what_changed_since_the_last_good_start() {
    let update = |time| {
        event(
            time,
            "Microsoft-Windows-WindowsUpdateClient",
            19,
            &[("updateTitle", "KB1")],
        )
    };
    let second = [
        begin("13:20:10"),
        vec![event("13:20:12", POWER, 41, &[("BugcheckCode", "126")])],
    ]
    .concat();
    let events = [
        good_start(),
        vec![update("13:09:00")],
        begin("13:15:00"),
        second,
    ]
    .concat();
    let report = made(vec![], events, true);
    assert_eq!(report.about, Some(1));
    let crashed = &report.starts[1];
    assert_eq!(crashed.changes[0].text, "Update: KB1");
    assert_eq!(
        crashed.changes_since.as_deref(),
        Some("on 30 December at 14:03")
    );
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

#[test]
fn nothing_personal_is_in_the_report() {
    let secrets = [
        "marie",
        "dupont",
        "laptop-7",
        "my wifi",
        "192.168.1.20",
        "1234-5678",
        "letters",
        "00-1a-2b",
        "s-1-5-21",
        "111111-222222",
    ];
    let key = "111111-222222-333333-444444-555555-666666-777777-888888";
    let mut events = after("126", "0");
    events.extend([
        event(
            "13:20:20",
            "User32",
            1074,
            &[("param2", "LAPTOP-7"), ("param7", "LAPTOP-7\\Marie Dupont")],
        ),
        event(
            "13:20:21",
            "Microsoft-Windows-WLAN-AutoConfig",
            8001,
            &[("SSID", "My wifi"), ("Ip", "192.168.1.20")],
        ),
        event(
            "13:20:22",
            "Service Control Manager",
            7000,
            &[("param1", "Sync of Marie"), ("param2", "C:\\Letters\\a")],
        ),
        event(
            "13:20:23",
            "Service Control Manager",
            7045,
            &[("ServiceName", "S-1-5-21-1-2-3-1001 00-1A-2B-3C-4D-5E")],
        ),
        event(
            "13:20:24",
            "Microsoft-Windows-WindowsUpdateClient",
            19,
            &[("updateTitle", key)],
        ),
        event(
            "13:20:25",
            "btrfs",
            1000,
            &[("1", "\\Users\\Marie\\Letters")],
        ),
    ]);
    let mut froze = loader(
        58,
        "19:40:02",
        "stopped: can't read \\Users\\Marie\\Letters",
    );
    froze.options = Some(format!("KEY={key} {key}"));
    let mut private = Private::default();
    private.learn(&events);
    let starts = put_together(vec![froze], events, false);
    let missing = vec!["LAPTOP-7: can't open C:\\Users\\Marie".into()];
    let report = report(&starts, missing, None, &TimeZone::UTC, &private);
    let json = serde_json::to_string(&report).unwrap().to_lowercase();
    assert!(json.contains("sync of (name)"), "{json}");
    for secret in secrets {
        assert!(!json.contains(secret), "{secret} is in {json}");
    }
}

#[test]
fn a_wake_up_does_not_make_an_old_problem_new() {
    let failed = |time| {
        event(
            time,
            "Service Control Manager",
            7000,
            &[("param1", "wobtest"), ("param2", "%%2")],
        )
    };
    let mut events = begin("10:00:00");
    events.extend([
        failed("10:00:20"),
        event("10:30:00", POWER, 42, &[("TargetState", "5")]),
    ]);
    events.push(event("10:30:01", POWER, 107, &[("TargetState", "5")]));
    events.push(shutdown("11:00:00"));
    events.extend(begin("12:00:00"));
    events.push(failed("12:00:20"));
    let report = made(vec![], events, true);
    assert_eq!(report.answer, "Nothing went wrong in the last start.");
    assert!(report.starts[1].woke && report.starts[0].problems[0].usual);
}
