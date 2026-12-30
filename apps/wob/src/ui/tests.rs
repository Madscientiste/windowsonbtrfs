use console::measure_text_width;

use super::{
    Ui,
    rich::Rich,
    theme::{Badge, Theme, duration, sanitize},
    use_rich,
};
use crate::{
    event::Event,
    verdict::{Outcome, Report},
};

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

fn render_test_list(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    for (name, summary, items) in [
        (
            "quick",
            "No VM",
            &[
                ("hive-log", "Repair a half-written registry, without a VM"),
                (
                    "unit",
                    "Check the driver and boot loader logic without starting Windows",
                ),
            ][..],
        ),
        (
            "damage",
            "Nothing is lost when things go wrong, in one VM per test",
            &[
                (
                    "power-cut",
                    "Cut power while Windows writes, and check that saved files survive",
                ),
                (
                    "shrink-while-reading",
                    "Shrink C: while another program reads a large file from it",
                ),
            ],
        ),
    ] {
        ui.emit(&Event::Group { name, summary });
        for (test, about) in items {
            ui.emit(&Event::Item {
                kind: "test",
                name: test,
                summary: about,
            });
        }
    }
    ui.snapshot()
}

fn render_prove(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    ui.emit(&Event::Item {
        kind: "driver",
        name: "old driver",
        summary: "from main (a1b2c3d), in win11-btrfs-wob-11111111",
    });
    ui.emit(&Event::Item {
        kind: "driver",
        name: "new driver",
        summary: "from working tree, in win11-btrfs-wob-22222222",
    });
    let proven = Report::new(
        "rename-across-dirs",
        &[
            vec![(
                Outcome::Failed("FAIL: destination file vanished after move".into()),
                ".lab/logs/old.log".into(),
            )],
            vec![(Outcome::Passed, ".lab/logs/new.log".into())],
            vec![(Outcome::Passed, ".lab/logs/ntfs.log".into())],
        ],
    );
    let mut still = Report::new(
        "power-cut",
        &[
            vec![
                (
                    Outcome::Failed("FAIL: file hash mismatch after cut 4".into()),
                    ".lab/logs/old-1.log".into(),
                ),
                (Outcome::Passed, ".lab/logs/old-2.log".into()),
                (
                    Outcome::Failed("FAIL: file hash mismatch after cut 4".into()),
                    ".lab/logs/old-3.log".into(),
                ),
            ],
            vec![
                (
                    Outcome::Failed("FAIL: file hash mismatch after cut 4".into()),
                    ".lab/logs/new-1.log".into(),
                ),
                (Outcome::Passed, ".lab/logs/new-2.log".into()),
                (
                    Outcome::Failed("FAIL: file hash mismatch after cut 4".into()),
                    ".lab/logs/new-3.log".into(),
                ),
            ],
            vec![
                (Outcome::Passed, ".lab/logs/ntfs-1.log".into()),
                (Outcome::Passed, ".lab/logs/ntfs-2.log".into()),
                (Outcome::Passed, ".lab/logs/ntfs-3.log".into()),
            ],
        ],
    );
    still.rerun = Some("cargo wob prove power-cut --ntfs --before main --times 3".into());
    let mut unclear = Report::new(
        "defender",
        &[
            vec![(
                Outcome::Failed("FAIL: scan timed out".into()),
                ".lab/logs/old-def.log".into(),
            )],
            vec![
                (
                    Outcome::Failed("FAIL: scan timed out".into()),
                    ".lab/logs/new-def-1.log".into(),
                ),
                (
                    Outcome::Unclear(
                        "\x1b[2JQEMU exit 137 (124 means the run timed out)\x07".into(),
                    ),
                    ".lab/logs/new-def-2.log".into(),
                ),
            ],
        ],
    );
    unclear.rerun = Some("cargo wob prove defender --times 2".into());
    for report in [&proven, &still, &unclear] {
        ui.emit(&Event::Verdict(report));
    }
    ui.emit(&Event::Summary {
        ok: false,
        message: "1 of 3 proven in 1m 42s",
    });
    ui.snapshot()
}

fn assert_fits(text: &str, width: usize) {
    for l in text
        .lines()
        .filter(|l| !l.contains("  log ") && !l.contains("  again ") && !l.contains("cargo wob "))
    {
        let got = measure_text_width(l);
        assert!(got <= width, "line exceeded {width} columns ({got}): {l:?}");
    }
    assert!(!text.contains('\x1b') && !text.contains('\x07'));
}

#[test]
fn live_and_failure_screens_fit_60_and_120_columns() {
    let cmd = "cargo wob test power-cut --vm win11-btrfs-old -- 10 'two  words' 'a much longer argument here'";
    for w in [60, 80, 120] {
        let list = render_test_list(Theme::new(w, false));
        assert_fits(&list, w);
        assert!(list.contains("quick  No VM") && list.contains("shrink-while-reading"));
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
        ui.emit(&Event::Summary {
            ok: false,
            message: "1 passed, 1 failed: pc",
        });
        let t = ui.snapshot();
        assert_fits(&t, w);
        assert!(!t.contains("ok.log") && !t.contains("0 FAIL") && !t.contains("FAIL: mismatch"));
        assert!(
            t.contains("mismatch")
                && t.contains("... 3 earlier lines in log")
                && t.contains("Failed:")
        );
        assert!(
            t.lines().any(|l| l.contains(cmd)),
            "command broken at {w}:\n{t}"
        );
    }
}

#[test]
fn prove_screen_fits_60_and_120_columns() {
    let want_cmd = "cargo wob prove power-cut --ntfs --before main --times 3";
    for width in [60, 80, 120] {
        let text = render_prove(Theme::new(width, false));
        assert_fits(&text, width);
        assert!(
            text.contains("[PROVEN]      rename-across-dirs")
                && text.contains("[FAIL]        power-cut")
                && text.contains("[UNCLEAR]     defender")
        );
        assert!(
            text.contains("FAIL 2/3") && text.contains("PASS 3/3") && text.contains("UNCLEAR 1/2")
        );
        assert!(text.contains("QEMU exit 137") && !text.contains("FAIL: file hash"));
        assert!(
            text.lines().any(|l| l.contains(want_cmd)),
            "prove again broken at {width}:\n{text}"
        );
    }
    let colored = render_prove(Theme::new(80, true));
    assert!(
        !colored.contains("\x1b[2J") && !colored.contains('\x07'),
        "control codes leaked in prove:\n{colored:?}"
    );
}

#[test]
fn retry_summary_keeps_layer_message_and_deduplicates_failed_list() {
    let ui = Rich::captured(Theme::new(120, false));
    for (task, ok) in [
        ("test good", true),
        ("test shaky", false),
        ("test shaky again", true),
        ("test broken", false),
        ("test broken again", false),
    ] {
        ui.emit(&Event::Started {
            task,
            log: ".lab/logs/t.log",
            rerun: None,
        });
        ui.emit(&Event::Finished {
            task,
            ok,
            seconds: 5,
            log: ".lab/logs/t.log",
            rerun: Some("cargo wob test broken"),
        });
    }
    ui.emit(&Event::Summary {
        ok: false,
        message: "damage: 1 passed, 1 failed: broken, 1 passed only at the second try: shaky",
    });
    let text = ui.snapshot();
    assert!(
        text.contains("damage: 1 passed, 1 failed: broken, 1 passed only at the second try: shaky")
    );
    let failed_section = text.split("Failed:").nth(1).unwrap();
    assert_eq!(failed_section.matches("broken").count(), 2); // name + rerun cmd, once!
    assert!(!failed_section.contains("shaky"));
}

#[test]
#[ignore]
fn dump_screens() {
    let dir = std::env::var("WOB_DUMP_DIR").expect("set WOB_DUMP_DIR");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, render) in [
        ("03-test-list", render_test_list as fn(Theme) -> String),
        ("06-prove", render_prove as fn(Theme) -> String),
    ] {
        for (tag, width) in [("wide", 100), ("narrow", 60)] {
            std::fs::write(
                format!("{dir}/{name}-{tag}.ansi"),
                render(Theme::new(width, true)),
            )
            .unwrap();
        }
        std::fs::write(
            format!("{dir}/{name}-nocolor.ansi"),
            render(Theme::new(100, false)),
        )
        .unwrap();
    }
}
