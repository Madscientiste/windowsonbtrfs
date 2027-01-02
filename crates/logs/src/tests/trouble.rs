use super::{
    report::{both, good_start, made},
    *,
};
use crate::report::Trouble;

/// Many healthy computers have such a problem.
#[test]
fn a_service_that_stopped_is_small_trouble() {
    let stopped = [("param1", "Downloaded Maps Manager"), ("param2", "%%50")];
    let small = event("13:21:00", "Service Control Manager", 7023, &stopped);
    let events = [good_start(), begin("13:20:10"), vec![small]].concat();
    let report = made(both(), events, true);
    assert!(report.answer.ends_with("But Windows reported 1 problem."));
    assert_eq!(report.trouble, Trouble::Small);
}
