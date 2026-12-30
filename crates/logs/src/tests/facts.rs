use super::*;
use crate::{
    facts::{Kind, changes, problems},
    privacy::Private,
};

const SERVICES: &str = "Service Control Manager";

fn texts(events: &[Event]) -> Vec<String> {
    problems(events, &Private::default())
        .into_iter()
        .map(|f| f.text)
        .collect()
}

#[test]
fn problems_are_in_plain_words() {
    let events = [
        event(
            "13:00:01",
            SERVICES,
            7000,
            &[("param1", "Printer"), ("param2", "%%1053")],
        ),
        event(
            "13:00:02",
            SERVICES,
            7023,
            &[("param1", "Network List"), ("param2", "%%21")],
        ),
        event("13:00:03", SERVICES, 7026, &[("param1", "\r\nCSC\r\ndam")]),
        event("13:00:04", "disk", 7, &[("1", "\\Device\\Harddisk1\\DR1")]),
        event("13:00:05", "stornvme", 11, &[("1", "\\Device\\RaidPort0")]),
        event(
            "13:00:06",
            "Microsoft-Windows-Kernel-PnP",
            219,
            &[("FailureName", "\\Driver\\WUDFRd")],
        ),
    ];
    assert_eq!(
        texts(&events),
        [
            "Printer did not start: it did not answer in time (error 1053)",
            "Network List stopped: error 21",
            "These drivers did not load at the start: CSC dam",
            "Disk 1 has a bad block",
            "A disk had an error in its controller",
            "The driver WUDFRd did not load",
        ]
    );
}

#[test]
fn our_driver_speaks_without_the_name_of_the_folder() {
    let bytes = "0000000001000000000000002E0004C004100000BB0000C000000000";
    let events = [
        event("13:00:01", "btrfs", 46, &[("Binary", bytes)]),
        event(
            "13:00:02",
            "btrfs",
            1000,
            &[(
                "2",
                "\\$WobUndo\\12: the rollback of a file transaction stopped",
            )],
        ),
        event(
            "13:00:03",
            "btrfs",
            9,
            &[("1", "\\Device\\Btrfs"), ("Binary", bytes)],
        ),
        event("13:00:04", "btrfs", 10, &[("Binary", "\u{e9}\u{e9}")]),
    ];
    assert_eq!(
        texts(&events),
        [
            "Our driver could not undo a file transaction. Its undo folder stays on the disk.",
            "Our btrfs driver reported event 9, with the error 0xC00000BB",
            "Our btrfs driver reported event 10",
        ]
    );
}

#[test]
fn the_same_problem_is_said_once_with_its_count() {
    let bad = |time| event(time, "disk", 7, &[("1", "\\Device\\Harddisk0\\DR0")]);
    let facts = problems(
        &[bad("13:00:01"), bad("13:00:02"), bad("13:00:03")],
        &Private::default(),
    );
    assert_eq!(
        (facts.len(), facts[0].times, facts[0].at),
        (1, 3, at("13:00:01"))
    );
}

#[test]
fn what_was_installed_is_listed() {
    let events = [
        event(
            "13:00:01",
            "Microsoft-Windows-WindowsUpdateClient",
            19,
            &[("updateTitle", "2026-12 Update (KB5143899)")],
        ),
        event(
            "13:00:02",
            "Microsoft-Windows-UserPnp",
            20001,
            &[("DriverName", "oem3.inf"), ("DriverVersion", "10.0.1.5")],
        ),
        event(
            "13:00:03",
            SERVICES,
            7045,
            &[
                ("ServiceName", "KslD"),
                ("ServiceType", "kernel mode driver"),
            ],
        ),
        event(
            "13:00:04",
            SERVICES,
            7045,
            &[
                ("ServiceName", "Steam"),
                ("ServiceType", "user mode service"),
            ],
        ),
        event("13:00:05", SERVICES, 7040, &[("param1", "BITS")]),
    ];
    let facts = changes(&events, &Private::default());
    let all: Vec<_> = facts.iter().map(|f| (f.kind, f.text.as_str())).collect();
    assert_eq!(
        all,
        [
            (Kind::Update, "Update: 2026-12 Update (KB5143899)"),
            (Kind::Driver, "Driver: oem3.inf 10.0.1.5"),
            (Kind::Driver, "Driver: KslD"),
            (Kind::Service, "Service: Steam"),
        ]
    );
}

#[test]
fn an_event_that_we_do_not_know_is_never_shown() {
    let events = [event(
        "13:00:01",
        "Microsoft-Windows-WLAN-AutoConfig",
        8001,
        &[("SSID", "My wifi")],
    )];
    assert!(texts(&events).is_empty());
    assert!(changes(&events, &Private::default()).is_empty());
}
