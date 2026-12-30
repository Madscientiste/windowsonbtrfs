use jiff::tz::TimeZone;

use super::*;
use crate::{privacy::Private, report::report};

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
    let report = report(
        &put_together(vec![], events, true),
        vec![],
        None,
        &TimeZone::UTC,
        &Private::default(),
    );
    assert!(report.answer.ends_with("Windows runs now."), "{report:?}");
    assert!(report.starts[1].woke && report.starts[0].problems[0].usual);
}
