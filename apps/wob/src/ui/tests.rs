use console::measure_text_width;

use super::theme::{Badge, Theme, duration, sanitize};
use crate::event::Event;

#[test]
fn durations_are_short() {
    assert_eq!(
        (duration(9), duration(60), duration(754)),
        ("9s".into(), "1m 00s".into(), "12m 34s".into())
    );
}

#[test]
fn theme_badges_and_leaders_fit_60_and_120_columns() {
    for width in [60, 120] {
        let t = Theme::new(width, false);
        assert_eq!(
            (t.badge(Badge::Pass), t.badge(Badge::Fail)),
            ("[PASS]".into(), "[FAIL]".into())
        );
        let line = format!("  {}", t.leader_line("[PASS]  test boot", "14s"));
        assert!(
            measure_text_width(&line) <= width && !line.contains('\x1b'),
            "{line:?}"
        );
    }
    assert_eq!(
        sanitize("\x1b[2J\x1b[31mok\x07\tnow\nnext\r"),
        "ok now next"
    );
}

#[test]
fn json_keeps_event_names_and_adds_task_log_and_rerun() {
    let s = serde_json::to_value(Event::Started {
        task: "t",
        log: "a.log",
        rerun: Some("r"),
    })
    .unwrap();
    let o = serde_json::to_value(Event::Output {
        task: "t",
        log: "a.log",
        line: "ok",
    })
    .unwrap();
    let f = serde_json::to_value(Event::Finished {
        task: "t",
        ok: false,
        seconds: 12,
        log: "a.log",
        rerun: Some("r"),
    })
    .unwrap();
    assert_eq!(
        (s["event"].as_str(), s["log"].as_str(), s["rerun"].as_str()),
        (Some("started"), Some("a.log"), Some("r"))
    );
    assert_eq!(
        (o["event"].as_str(), o["task"].as_str(), o["log"].as_str()),
        (Some("output"), Some("t"), Some("a.log"))
    );
    assert_eq!(
        (f["event"].as_str(), f["rerun"].as_str()),
        (Some("finished"), Some("r"))
    );
}
