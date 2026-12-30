use console::measure_text_width;

use super::{
    Ui,
    rich::Rich,
    theme::{Badge, Theme, duration, sanitize},
    use_rich,
};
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
    assert!(
        !use_rich(true, Some("dumb"))
            && use_rich(true, Some("xterm"))
            && !use_rich(false, Some("xterm"))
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

#[test]
fn live_and_failure_screens_fit_60_and_120_columns() {
    let cmd = "cargo wob test power-cut --vm win11-btrfs-old -- 10 'two  words' 'a much longer argument here'";
    for w in [60, 80, 120] {
        let ui = Rich::captured(Theme::new(w, false));
        let start = |task, log, rerun| ui.emit(&Event::Started { task, log, rerun });
        let out = |task, log, line| ui.emit(&Event::Output { task, log, line });
        let fin = |task, ok, seconds, log, rerun| {
            ui.emit(&Event::Finished {
                task,
                ok,
                seconds,
                log,
                rerun,
            })
        };
        start("test boot", "ok.log", None);
        fin("test boot", true, 14, "ok.log", None);
        start("test def", "def.log", None);
        out("test def", "def.log", "waiting");
        ui.set_elapsed("test def", 19);
        start("test pc", "pc.log", Some(cmd));
        let sample = "l1\nl2\nT PASS  0 FAIL so far\nl4\nl5\nl6\nerror: FAIL: mismatch\n\x1b[2Jsha256 bad\nl9";
        sample.lines().for_each(|l| out("test pc", "pc.log", l));
        fin("test pc", false, 48, "pc.log", Some(cmd));
        let t = ui.snapshot();
        for l in t
            .lines()
            .filter(|l| !l.contains("  log   ") && !l.contains("  again  "))
        {
            assert!(measure_text_width(l) <= w, "line > {w}: {l:?}");
        }
        assert!(
            !t.contains('\x1b')
                && !t.contains("ok.log")
                && !t.contains("0 FAIL")
                && !t.contains("FAIL: mismatch")
        );
        assert!(t.contains("[PASS]  test boot") && t.contains("test def") && t.contains("19s"));
        assert!(
            t.contains("mismatch")
                && t.contains("... 3 earlier lines in log")
                && t.contains("sha256 bad")
        );
        assert!(
            t.lines().any(|l| l.contains(cmd)),
            "command broken at {w}:\n{t}"
        );
    }
}
