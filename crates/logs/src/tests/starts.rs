use super::*;
use crate::boot_log::LoaderEnd;

const DONE: &str = "handed over to Windows";

fn ends(loader: Vec<LoaderStart>, events: Vec<Event>, running: bool) -> Vec<End> {
    put_together(loader, events, running)
        .into_iter()
        .map(|s| s.end)
        .collect()
}

fn power_loss(time: &str, code: &str) -> Event {
    event(
        time,
        POWER,
        41,
        &[
            ("BugcheckCode", code),
            ("BugcheckParameter1", "0x5"),
            ("PowerButtonTimestamp", "0"),
        ],
    )
}

#[test]
fn a_loader_start_and_its_windows_become_one_start() {
    let events = [
        begin("13:03:30"),
        vec![shutdown("13:10:00")],
        begin("13:20:10"),
    ]
    .concat();
    let loader = vec![loader(57, "14:03:21", DONE), loader(58, "14:20:00", DONE)];
    let starts = put_together(loader, events, true);
    assert_eq!(starts.len(), 2);
    assert!(
        starts
            .iter()
            .all(|s| s.loader.is_some() && s.windows.is_some())
    );
    assert_eq!(
        (&starts[0].end, &starts[1].end),
        (&End::Clean, &End::Running)
    );
}

#[test]
fn a_loader_that_froze_stands_alone_between_two_windows() {
    let events = [
        begin("13:03:30"),
        vec![shutdown("13:10:00")],
        begin("13:22:10"),
    ]
    .concat();
    let loader = vec![
        loader(57, "14:03:21", DONE),
        loader(58, "14:21:50", "linking files"),
        loader(59, "14:22:01", DONE),
    ];
    let during = End::InLoader(LoaderEnd::During("linking files".into()));
    assert_eq!(
        ends(loader, events, true),
        [End::Clean, during, End::Running]
    );
}

#[test]
fn a_blue_screen_belongs_to_the_start_before() {
    let mut second = begin("13:20:10");
    second.push(power_loss("13:20:12", "126"));
    let starts = put_together(vec![], [begin("13:03:30"), second].concat(), true);
    let crash = Crash {
        shared: false,
        code: 0x7e,
        parameters: vec!["0x5".into()],
    };
    assert_eq!(starts[0].end, End::Crashed(crash));
}

#[test]
fn the_crash_report_alone_is_enough() {
    let mut second = begin("13:20:10");
    let text = "0x0000007e (0xffffffffc0000005, 0x01, 0x02, 0x03)";
    second.push(event("13:20:40", CRASH_REPORT, 1001, &[("param1", text)]));
    let starts = put_together(vec![], [begin("13:03:30"), second].concat(), true);
    let End::Crashed(crash) = &starts[0].end else {
        panic!("{:?}", starts[0].end)
    };
    assert_eq!((crash.code, crash.parameters.len()), (0x7e, 4));
}

#[test]
fn a_power_loss_during_the_shutdown_is_not_a_clean_end() {
    let mut second = begin("13:20:10");
    second.push(power_loss("13:20:12", "0"));
    let events = [begin("13:03:30"), vec![shutdown("13:10:00")], second].concat();
    assert_eq!(
        ends(vec![], events, true)[0],
        End::Cut {
            power_button: false,
            during_shutdown: true
        }
    );
}

#[test]
fn a_crash_before_the_first_event_belongs_to_the_loader_start_without_windows() {
    let mut third = begin("13:22:10");
    third.push(power_loss("13:22:12", "126"));
    let events = [begin("13:03:30"), vec![shutdown("13:10:00")], third].concat();
    let loader = vec![
        loader(57, "14:03:21", DONE),
        loader(58, "14:15:00", DONE),
        loader(59, "14:22:01", DONE),
    ];
    let ends = ends(loader, events, true);
    assert_eq!(ends[0], End::Clean);
    assert!(matches!(ends[1], End::Crashed(_)));
}

#[test]
fn windows_that_wrote_nothing_is_not_called_a_crash() {
    let events = [begin("13:03:30"), vec![shutdown("13:10:00")]].concat();
    let loader = vec![
        loader(56, "09:00:00", DONE),
        loader(57, "14:03:21", DONE),
        loader(58, "14:15:00", DONE),
    ];
    // The first one is older than the event log, so nothing is known about it.
    assert_eq!(
        ends(loader, events, false),
        [End::Unknown, End::Clean, End::NoTrace]
    );
}

#[test]
fn a_snapshot_keeps_its_own_events() {
    let events = [begin("13:03:30"), vec![shutdown("13:10:00")]].concat();
    let mut snapshot = loader(58, "14:15:00", DONE);
    snapshot.choice = Some("snapshot 257".into());
    assert_eq!(
        ends(vec![snapshot], events, false),
        [End::Clean, End::InSnapshot]
    );
}

#[test]
fn a_windows_that_is_off_without_a_shutdown_stays_open() {
    assert_eq!(ends(vec![], begin("13:03:30"), false), [End::Open]);
    let sleep = |state| {
        [
            begin("13:03:30"),
            vec![event("13:05:00", POWER, 42, &[("TargetState", state)])],
        ]
        .concat()
    };
    assert_eq!(ends(vec![], sleep("5"), false), [End::Hibernated]);
    assert_eq!(ends(vec![], sleep("4"), false), [End::Open]);
}

#[test]
fn events_on_the_wrong_side_of_a_start_go_back_to_their_own() {
    // The order in which a real Windows 11 wrote them.
    let mut events = begin("13:03:30");
    events.push(event("13:04:00", EVENT_LOG, 6005, &[]));
    events.push(event("13:09:58", EVENT_LOG, 6006, &[]));
    events.push(event("13:20:20", EVENT_LOG, 6008, &[]));
    events.push(event("13:20:20", EVENT_LOG, 6005, &[]));
    events.push(shutdown("13:10:00"));
    events.extend(begin("13:20:10"));
    let starts = put_together(vec![], events, true);
    let ids = |start: &Start| {
        start
            .windows
            .as_ref()
            .unwrap()
            .events
            .iter()
            .map(|e| e.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&starts[0]), [12, 238, 6005, 6006, 13]);
    assert_eq!(ids(&starts[1]), [6008, 6005, 12, 238]);
}

#[test]
fn a_clock_that_was_set_back_does_not_mix_two_starts() {
    let mut events = begin("22:12:01");
    events.push(event("22:14:11", EVENT_LOG, 6005, &[]));
    events.push(event("13:18:46", EVENT_LOG, 6006, &[]));
    events.push(event("13:19:28", EVENT_LOG, 6005, &[]));
    events.push(shutdown("13:18:53"));
    events.extend(begin("13:19:00"));
    let starts = put_together(vec![], events, true);
    assert_eq!(starts[0].windows.as_ref().unwrap().events.len(), 5);
    assert_eq!(starts[0].end, End::Clean);
    assert_eq!(starts[1].windows.as_ref().unwrap().events.len(), 3);
}

#[test]
fn a_log_that_begins_in_the_middle_says_so() {
    let events = [vec![shutdown("12:00:00")], begin("13:03:30")].concat();
    let starts = put_together(vec![], events, true);
    assert_eq!(starts.len(), 2);
    assert!(!starts[0].windows.as_ref().unwrap().whole);
    assert!(put_together(vec![], vec![], true).is_empty());
}

#[test]
fn a_windows_that_never_came_back_is_open_too() {
    let loader = vec![loader(58, "14:20:00", "linking files")];
    let ends = ends(loader, begin("13:03:30"), false);
    assert_eq!(ends[0], End::Open);
}

#[test]
fn events_of_another_log_join_their_start() {
    let events = [begin("13:03:30"), begin("13:20:10")].concat();
    let mut starts = put_together(vec![], events, true);
    let update = |time| event(time, "Microsoft-Windows-Servicing", 2, &[]);
    add_events(
        &mut starts,
        vec![update("12:00:00"), update("13:05:00"), update("13:30:00")],
    );
    let count = |i: usize| starts[i].windows.as_ref().unwrap().events.len();
    assert_eq!((count(0), count(1)), (3, 3));
}

#[test]
fn the_clock_of_the_loader_gets_the_time_zone_of_its_neighbour() {
    let froze = || vec![loader(58, "14:20:00", "linking files")];
    let starts = put_together(froze(), begin("13:03:30"), false);
    assert_eq!(starts[1].began, Some(at("13:20:00")));
    assert_eq!(put_together(froze(), vec![], false)[0].began, None);
}

#[test]
fn a_long_press_on_the_power_button_is_seen() {
    let mut second = begin("13:20:10");
    let data = [
        ("PowerButtonTimestamp", "0"),
        ("LongPowerButtonPressDetected", "true"),
    ];
    second.push(event("13:20:12", POWER, 41, &data));
    let ends = ends(vec![], [begin("13:03:30"), second].concat(), true);
    assert!(matches!(
        ends[0],
        End::Cut {
            power_button: true,
            ..
        }
    ));
}

/// What Windows 11 wrote in the lab: it wakes with the old time, then reads the clock of the computer.
fn wake(old: &str, new: &str, clock: &str) -> Vec<Event> {
    let clock = format!("2026-12-30T{clock}.5000000Z");
    vec![
        event(
            old,
            POWER,
            107,
            &[("TargetState", "5"), ("WakeFromState", "5")],
        ),
        event(new, GENERAL, 1, &[("CmosTime", &clock)]),
        event(new, BOOT, 27, &[("BootType", "2")]),
    ]
}

#[test]
fn a_wake_from_hibernation_is_a_start_too() {
    let mut events = begin("20:12:16");
    events.push(event("20:13:58", POWER, 42, &[("TargetState", "5")]));
    events.extend(wake("20:13:59", "20:14:33", "21:14:33"));
    let log = || {
        vec![
            loader(7, "21:12:10", "handed over to Windows"),
            loader(8, "21:14:20", "handed over to Windows"),
        ]
    };
    let starts = put_together(log(), events.clone(), true);
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0].end, End::Hibernated);
    let woken = starts[1].windows.as_ref().unwrap();
    assert!(woken.woke && starts[1].loader.is_some());
    assert_eq!(
        (woken.began, &starts[1].end),
        (at("20:14:33"), &End::Running)
    );

    // A crash after the wake-up belongs to the woken Windows.
    events.push(power_loss("20:20:05", "239"));
    let split = events.len() - 1;
    events.splice(split..split, begin("20:20:00"));
    let ends = ends(log(), events, true);
    assert!(
        matches!(ends[..], [End::Hibernated, End::Crashed(_), End::Running]),
        "{ends:?}"
    );
}

#[test]
fn a_wake_from_normal_sleep_is_no_start() {
    let mut events = begin("20:12:16");
    events.push(event("20:13:58", POWER, 42, &[("TargetState", "4")]));
    let states = [("TargetState", "4"), ("WakeFromState", "4")];
    events.push(event("20:13:59", POWER, 107, &states));
    assert_eq!(ends(vec![], events, false), [End::Open]);
}

fn snapshot(number: u32, time: &str) -> LoaderStart {
    LoaderStart {
        choice: Some("snapshot 257".into()),
        ..loader(number, time, DONE)
    }
}

/// The snapshot was taken while start 1 ran. Starts 2 and 3 were in the normal Windows, and start 4 opened the snapshot.
#[test]
fn inside_a_snapshot_the_normal_windows_did_not_fail() {
    let mut events = begin("13:03:30");
    events.extend(begin("16:00:10"));
    events.push(power_loss("16:00:12", "0"));
    let mut log = vec![
        loader(1, "14:03:21", DONE),
        loader(2, "15:00:00", DONE),
        loader(3, "16:00:00", DONE),
        snapshot(4, "17:00:00"),
    ];
    let other = End::Elsewhere;
    let expected = [other.clone(), other.clone(), other.clone(), End::Running];
    assert_eq!(ends(log.clone(), events.clone(), true), expected);

    // The snapshot became the normal choice, and then lost its power.
    log.extend([loader(5, "17:20:00", DONE), loader(6, "17:40:00", DONE)]);
    events.extend([shutdown("16:10:00")].into_iter().chain(begin("16:20:10")));
    events.extend(begin("16:40:10"));
    events.push(power_loss("16:40:12", "0"));
    let ends = ends(log, events, true);
    assert_eq!(ends[..3], [other.clone(), other.clone(), other]);
    assert_eq!(ends[3], End::Clean);
    assert!(matches!(ends[4], End::Cut { .. }), "{ends:?}");
}

#[test]
fn from_linux_a_snapshot_does_not_blame_the_newer_starts() {
    let events = [
        begin("13:03:30"),
        vec![shutdown("13:04:00")],
        begin("16:00:10"),
    ]
    .concat();
    let log = vec![
        loader(1, "14:03:21", DONE),
        snapshot(2, "17:00:00"),
        loader(3, "18:00:00", DONE),
    ];
    assert_eq!(
        ends(log, events, false),
        [End::Clean, End::Open, End::Elsewhere]
    );
}

#[test]
fn a_crash_that_two_starts_can_have_is_shared() {
    let mut events = begin("13:03:30");
    events.extend(begin("14:20:10"));
    events.push(power_loss("14:20:11", "239"));
    let log = vec![
        loader(1, "14:03:21", DONE),
        loader(2, "14:30:00", DONE),
        loader(3, "15:20:00", DONE),
    ];
    let ends = ends(log, events, true);
    assert!(
        matches!(&ends[0], End::Crashed(crash) if crash.shared),
        "{ends:?}"
    );
    assert_eq!(ends[1], End::NoTrace);
}

#[test]
fn a_refused_wake_up_is_no_failure() {
    let mut events = begin("13:03:30");
    events.push(event("13:10:00", POWER, 42, &[("TargetState", "5")]));
    events.extend(begin("14:01:10"));
    let log = |next| {
        vec![
            loader(1, "14:03:21", DONE),
            loader(2, "15:00:00", DONE),
            loader(3, next, DONE),
        ]
    };
    let told = [events.clone(), vec![power_loss("14:01:12", "0")]].concat();
    for events in [events.clone(), told] {
        let expected = [End::Hibernated, End::DidNotWake, End::Running];
        assert_eq!(ends(log("15:01:00"), events, true), expected);
    }
    // A blue screen while it woke up has a code.
    events.push(power_loss("14:01:12", "239"));
    assert!(matches!(
        ends(log("15:01:00"), events, true)[1],
        End::Crashed(_)
    ));
    // An hour later, somebody started it by hand.
    let mut late = begin("13:03:30");
    late.push(event("13:10:00", POWER, 42, &[("TargetState", "5")]));
    late.extend(begin("15:01:10"));
    assert_eq!(ends(log("16:01:00"), late, true)[1], End::NoTrace);
}
