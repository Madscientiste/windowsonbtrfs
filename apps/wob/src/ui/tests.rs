use console::measure_text_width;

use super::theme::{Badge, Theme, duration};
use crate::event::Event;

#[test]
fn durations_are_short() {
    assert_eq!(duration(9), "9s");
    assert_eq!(duration(60), "1m 00s");
    assert_eq!(duration(754), "12m 34s");
}

#[test]
fn theme_badges_and_leaders_fit_60_and_120_columns() {
    for width in [60, 120] {
        let theme = Theme::new(width, false);
        assert_eq!(theme.badge(Badge::Pass), "[PASS]");
        assert_eq!(theme.badge(Badge::Fail), "[FAIL]");
        let line = format!("  {}", theme.leader_line("[PASS]  test boot", "14s"));
        assert!(measure_text_width(&line) <= width, "{line:?}");
        assert!(!line.contains('\x1b'));
    }
    assert_eq!(
        super::theme::sanitize("\x1b[2J\x1b[31mok\x07\tnow\r"),
        "ok now"
    );
}

#[test]
fn json_keeps_event_names_and_adds_task_log_and_rerun() {
    let started = serde_json::to_value(Event::Started {
        task: "test boot",
        log: ".lab/logs/boot.log",
    })
    .unwrap();
    assert_eq!(started["event"], "started");
    assert_eq!(started["log"], ".lab/logs/boot.log");
    let out = serde_json::to_value(Event::Output {
        task: "test boot",
        line: "ok",
    })
    .unwrap();
    assert_eq!(out["event"], "output");
    assert_eq!(out["task"], "test boot");
    let fin = serde_json::to_value(Event::Finished {
        task: "test boot",
        ok: false,
        seconds: 12,
        log: ".lab/logs/boot.log",
        rerun: Some("cargo wob test boot --mine"),
    })
    .unwrap();
    assert_eq!(fin["event"], "finished");
    assert_eq!(fin["rerun"], "cargo wob test boot --mine");
}
