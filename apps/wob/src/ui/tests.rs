use console::measure_text_width;

use super::{
    Ui,
    rich::Rich,
    theme::{Theme, duration},
};
use crate::event::Event;

fn render_test_list(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    let groups = [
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
            "features",
            "Windows works as it should, in one VM",
            &[
                (
                    "boot",
                    "Windows starts from btrfs, and its files survive a restart",
                ),
                (
                    "defender",
                    "Windows Defender finds a test virus on C:, and programs can change a file during a scan",
                ),
            ],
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
    ];
    for (name, summary, items) in groups {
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

fn assert_fits(text: &str, width: usize) {
    for line in text.lines() {
        let got = measure_text_width(line);
        assert!(
            got <= width,
            "line exceeded {width} columns ({got}): {line:?}"
        );
    }
    assert!(!text.contains('\x1b'), "no-color output must have no ANSI");
}

#[test]
fn durations_are_short() {
    assert_eq!(duration(9), "9s");
    assert_eq!(duration(60), "1m 00s");
    assert_eq!(duration(754), "12m 34s");
}

#[test]
fn test_list_renders_cleanly_at_60_and_120_columns() {
    for width in [60, 120] {
        let list = render_test_list(Theme::new(width, false));
        assert_fits(&list, width);
        assert!(list.contains("quick  No VM"), "{list}");
        assert!(list.contains("shrink-while-reading"), "{list}");
    }
}

#[test]
fn json_keeps_event_names_and_adds_task_and_rerun() {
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
        rerun: Some("wob test boot --mine"),
    })
    .unwrap();
    assert_eq!(fin["event"], "finished");
    assert_eq!(fin["seconds"], 12);
    assert_eq!(fin["log"], ".lab/logs/boot.log");
    assert_eq!(fin["rerun"], "wob test boot --mine");
}
