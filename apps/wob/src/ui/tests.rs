use console::measure_text_width;

use super::{
    Ui,
    rich::Rich,
    theme::{Badge, Theme, duration},
    use_rich,
};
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
    assert!(!use_rich(true, Some("dumb")));
    assert!(use_rich(true, Some("xterm-256color")));
    assert!(!use_rich(false, Some("xterm-256color")));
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

#[test]
fn live_and_failure_screens_fit_60_and_120_columns() {
    for width in [60, 120] {
        let ui = Rich::captured(Theme::new(width, false));
        ui.emit(&Event::Started {
            task: "test boot",
            log: ".lab/logs/ok.log",
        });
        ui.emit(&Event::Finished {
            task: "test boot",
            ok: true,
            seconds: 14,
            log: ".lab/logs/ok.log",
            rerun: None,
        });
        ui.emit(&Event::Started {
            task: "test defender",
            log: ".lab/logs/def.log",
        });
        ui.emit(&Event::Output {
            task: "test defender",
            line: "waiting for scan",
        });
        ui.set_elapsed("test defender", 19);
        ui.emit(&Event::Started {
            task: "test power-cut",
            log: ".lab/logs/pc.log",
        });
        for line in [
            "line 1: preparing disk",
            "line 2: booting VM",
            "T PASS  0 FAIL so far",
            "starting VM on VNC :3",
            "cut 4 of 10: power cut",
            "checking 12 saved files",
            "error: FAIL: file hash mismatch after cut 4",
            "\x1b[2Jexpected sha256 9f84a2c1, got 00000000",
            "leaving logs in .lab/runs/pc",
        ] {
            ui.emit(&Event::Output {
                task: "test power-cut",
                line,
            });
        }
        ui.emit(&Event::Finished {
            task: "test power-cut",
            ok: false,
            seconds: 48,
            log: ".lab/logs/pc.log",
            rerun: Some("cargo wob test power-cut --mine -- 10"),
        });
        let text = ui.snapshot();
        for line in text.lines() {
            let got = measure_text_width(line);
            assert!(
                got <= width,
                "line exceeded {width} columns ({got}): {line:?}"
            );
        }
        assert!(!text.contains('\x1b') && !text.contains(".lab/logs/ok.log"));
        assert!(text.contains("[PASS]  test boot") && text.contains("test defender"));
        assert!(
            text.contains("file hash mismatch after cut 4") && !text.contains("FAIL: file hash")
        );
        assert!(
            !text.contains("T PASS 0 FAIL so far") && text.contains("... 3 earlier lines in log")
        );
        assert!(
            text.contains("expected sha256 9f84a2c1")
                && text.contains("cargo wob test power-cut --mine -- 10")
        );
    }
}
