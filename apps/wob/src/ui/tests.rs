use console::measure_text_width;

use super::{
    Ui,
    rich::Rich,
    theme::{Badge, Theme, duration, sanitize},
    use_rich, welcome,
};
use crate::{
    commands::status::{DiskStatus, Entry, RunEntry, RunState, StatusReport},
    event::{Check, Event},
    lanes::Slot,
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

fn render_welcome(theme: Theme) -> String {
    welcome::render(&theme).join("\n")
}

fn render_setup_vm_errors(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    let checks = [
        Check::ok("Virtualization", "KVM works"),
        Check::ok("Lab tools", "all 17 are here"),
        Check::warning(
            "Memory",
            "5 GB free",
            "a VM uses 6 GB: close some programs first",
        ),
        Check::failed(
            "Docker",
            "installed, but it does not answer",
            "sudo systemctl start docker, and add yourself to the docker group",
        ),
    ];
    for check in &checks {
        ui.emit(&Event::Check(check));
    }
    ui.emit(&Event::Summary {
        ok: false,
        message: "One thing to fix, then run setup again",
    });
    ui.emit(&Event::Hint {
        text: "cargo wob setup",
    });
    ui.emit(&Event::Group {
        name: "VMs",
        summary: "2 ready in .lab/vms",
    });
    ui.emit(&Event::Item {
        kind: "vm",
        name: "win11",
        summary: "Microsoft Windows 11 Pro, build 26300",
    });
    ui.emit(&Event::Item {
        kind: "vm",
        name: "win11-btrfs",
        summary: "Microsoft Windows 11 Pro, build 26300",
    });
    ui.emit(&Event::Hint {
        text: "cargo wob test boot --vm win11-btrfs",
    });
    ui.emit(&Event::Error {
        message: "there is no VM named win11-custom. `wob vm list` lists them".into(),
    });
    ui.snapshot()
}

#[test]
fn welcome_setup_vm_and_errors_fit_60_and_120_columns() {
    for width in [60, 120] {
        let w = render_welcome(Theme::new(width, false));
        assert_fits(&w, width);
        for heading in ["Build", "Test", "Prove", "Look"] {
            assert!(w.contains(heading), "{w}");
        }
        assert!(w.contains("wob status"), "welcome missing status:\n{w}");
        let s = render_setup_vm_errors(Theme::new(width, false));
        assert_fits(&s, width);
        assert!(s.contains("[ OK ]") && s.contains("[WARN]") && s.contains("[FAIL]"));
        assert!(
            s.contains("next  cargo wob setup")
                && s.contains("next  cargo wob test boot --vm win11-btrfs")
        );
        assert!(s.contains("next  cargo wob vm list"));
    }
    let stopped = Rich::captured(Theme::new(80, false));
    stopped.emit(&Event::Error {
        message: "stopped".into(),
    });
    let out = stopped.snapshot();
    assert!(
        out.contains("[FAIL]  stopped") && !out.contains("next"),
        "{out}"
    );
}

fn render_status(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    let report = StatusReport {
        lanes_used: 2,
        lanes_limit: 4,
        running: vec![
            Slot {
                task: "wob test power-cut --mine".into(),
                who: "alice".into(),
                pid: 1942046,
            },
            Slot {
                task: "wob test defender --mine".into(),
                who: "alice".into(),
                pid: 1856307,
            },
        ],
        waiting: vec![Slot {
            task: "wob test hibernate --mine".into(),
            who: "bob".into(),
            pid: 1950112,
        }],
        disk: DiskStatus {
            used_mb: Some(104 * 1024),
            used_age_secs: Some(180),
            limit_gb: Some(120),
            free_gb: Some(84),
            folders: vec![
                ("vms".into(), 58 * 1024),
                ("iso".into(), 13 * 1024),
                ("builds".into(), 1024),
            ],
        },
        vms: vec![
            Entry {
                name: "win11-btrfs".into(),
                is_wob: false,
                size_mb: 24 * 1024 + 120,
                age_secs: 2 * 86400,
                detail: "Microsoft Windows 11 Pro, build 26300".into(),
            },
            Entry {
                name: "win11".into(),
                is_wob: false,
                size_mb: 21 * 1024 + 800,
                age_secs: 4 * 86400,
                detail: "Microsoft Windows 11 Pro, build 26300".into(),
            },
            Entry {
                name: "win11-btrfs-wob-7c3b324c".into(),
                is_wob: true,
                size_mb: 512,
                age_secs: 14 * 60,
                detail: "wob VM".into(),
            },
        ],
        builds: vec![
            Entry {
                name: "winbtrfs-wob-ca580a6d".into(),
                is_wob: true,
                size_mb: 12,
                age_secs: 17 * 60,
                detail: "wob build".into(),
            },
            Entry {
                name: "bootloader-wob-435eaee3".into(),
                is_wob: true,
                size_mb: 3,
                age_secs: 3600,
                detail: "wob build".into(),
            },
        ],
        runs: vec![
            RunEntry {
                task: "test features".into(),
                state: RunState::Pass,
                seconds: 181,
                age_secs: 360,
                log: ".lab/logs/1.log".into(),
            },
            RunEntry {
                task: "swap-driver".into(),
                state: RunState::Pass,
                seconds: 4,
                age_secs: 840,
                log: ".lab/logs/2.log".into(),
            },
            RunEntry {
                task: "test power-cut".into(),
                state: RunState::Fail,
                seconds: 48,
                age_secs: 1080,
                log: ".lab/logs/3.log".into(),
            },
            RunEntry {
                task: "test boot".into(),
                state: RunState::Pass,
                seconds: 42,
                age_secs: 2340,
                log: ".lab/logs/4.log".into(),
            },
            RunEntry {
                task: "test defender".into(),
                state: RunState::Unknown,
                seconds: 0,
                age_secs: 5400,
                log: ".lab/logs/5.log".into(),
            },
        ],
    };
    ui.emit(&Event::Status(&report));
    ui.snapshot()
}

#[test]
fn status_screen_fits_60_and_120_columns() {
    for width in [60, 120] {
        let out = render_status(Theme::new(width, false));
        assert_fits(&out, width);
        assert!(out.contains("2 of 4 VM places used"), "{out}");
        assert!(out.contains("[LIVE]") && out.contains("[WAIT]"), "{out}");
        assert!(
            out.contains("104.0 GB of 120 GB limit") && out.contains("84 GB free"),
            "{out}"
        );
        assert!(out.contains("win11-btrfs-wob-7c3b324c") && out.contains("winbtrfs-wob-ca580a6d"));
        assert!(
            out.contains("Last 10 runs")
                && out.contains("[FAIL]     test power-cut")
                && out.contains("[UNKNOWN]  test defender")
        );
    }
    let dirty = StatusReport {
        lanes_used: 1,
        lanes_limit: 4,
        running: vec![Slot {
            task: "wob test h -- one\ntwo \x1b[31mred\x07".into(),
            who: "a\nb".into(),
            pid: 42,
        }],
        waiting: vec![Slot {
            task: "wob test q -- \x1b[2Jbad\nline".into(),
            who: "c".into(),
            pid: 43,
        }],
        disk: DiskStatus {
            used_mb: None,
            used_age_secs: None,
            limit_gb: None,
            free_gb: None,
            folders: Vec::new(),
        },
        vms: Vec::new(),
        builds: Vec::new(),
        runs: Vec::new(),
    };
    let rendered = super::status::render(&Theme::new(100, true), &dirty).join("\n");
    assert!(
        rendered.contains("one two red") && rendered.contains("bad line"),
        "{rendered:?}"
    );
    assert!(
        !rendered.contains("\x1b[31m")
            && !rendered.contains("\x1b[2J")
            && !rendered.contains('\x07'),
        "control codes leaked in status:\n{rendered:?}"
    );
    let plain = super::status::render_plain(&dirty).join("\n");
    assert!(
        plain.contains("running: wob test h -- one two red (pid 42)")
            && plain.contains("waiting: wob test q -- bad line")
            && !plain.contains('\x1b')
            && !plain.contains('\x07'),
        "{plain:?}"
    );
}

fn render_running(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    for (task, seconds) in [("test boot", 14), ("test data-drive", 31)] {
        ui.emit(&Event::Started {
            task,
            log: ".lab/logs/ok.log",
            rerun: None,
        });
        ui.emit(&Event::Finished {
            task,
            ok: true,
            seconds,
            log: ".lab/logs/ok.log",
            rerun: None,
        });
    }
    for (i, (task, secs, lines)) in [
        (
            "test defender",
            19,
            &[
                "copying eicar-test.com to C:\\scan-test",
                "waiting for Windows Defender scan result",
            ][..],
        ),
        (
            "test power-cut",
            41,
            &[
                "cut 6 of 10: restarting VM after power loss",
                "checking btrfs tree and 12 saved file hashes",
            ],
        ),
        (
            "build driver",
            8,
            &["[14/42] Building C object src/btrfs.c.obj"],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let log = format!(".lab/logs/run-{i}.log");
        ui.emit(&Event::Started {
            task,
            log: &log,
            rerun: None,
        });
        for line in lines {
            ui.emit(&Event::Output {
                task,
                log: &log,
                line,
            });
        }
        ui.set_elapsed(task, secs);
    }
    ui.snapshot()
}

fn render_failure_and_summary(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    ui.emit(&Event::Started {
        task: "test boot",
        log: ".lab/logs/boot.log",
        rerun: Some("cargo wob test boot --mine"),
    });
    ui.emit(&Event::Finished {
        task: "test boot",
        ok: true,
        seconds: 14,
        log: ".lab/logs/boot.log",
        rerun: Some("cargo wob test boot --mine"),
    });
    ui.emit(&Event::Started {
        task: "test power-cut",
        log: ".lab/logs/1735581024-3-test-power-cut.log",
        rerun: Some("cargo wob test power-cut --mine -- 10"),
    });
    for line in [
        "line 1: preparing disk",
        "line 2: booting VM",
        "T PASS  0 FAIL so far",
        "starting VM win11-btrfs-wob-e5f60718 on VNC :3",
        "cut 4 of 10: power cut during write",
        "checking 12 saved files on C:\\test",
        "error: FAIL: file hash mismatch after cut 4",
        "expected sha256 9f84a2c1, got 00000000",
        "leaving logs in .lab/runs/1735581024-3-test-power-cut",
    ] {
        ui.emit(&Event::Output {
            task: "test power-cut",
            log: ".lab/logs/1735581024-3-test-power-cut.log",
            line,
        });
    }
    ui.emit(&Event::Finished {
        task: "test power-cut",
        ok: false,
        seconds: 48,
        log: ".lab/logs/1735581024-3-test-power-cut.log",
        rerun: Some("cargo wob test power-cut --mine -- 10"),
    });
    ui.emit(&Event::Started {
        task: "test data-drive",
        log: ".lab/logs/data.log",
        rerun: Some("cargo wob test data-drive --mine"),
    });
    ui.emit(&Event::Finished {
        task: "test data-drive",
        ok: true,
        seconds: 31,
        log: ".lab/logs/data.log",
        rerun: Some("cargo wob test data-drive --mine"),
    });
    ui.emit(&Event::Skipped {
        task: "test hive-log",
        reason: "needs DISK.qcow2",
    });
    ui.emit(&Event::Summary {
        ok: false,
        message: "2 passed, 1 failed: power-cut",
    });
    ui.snapshot()
}

#[test]
#[ignore]
fn dump_screens() {
    let dir = std::env::var("WOB_DUMP_DIR").expect("set WOB_DUMP_DIR");
    std::fs::create_dir_all(&dir).unwrap();
    type Screen = (&'static str, fn(Theme) -> String);
    let screens: [Screen; 7] = [
        ("01-welcome", render_welcome),
        ("02-status", render_status),
        ("03-test-list", render_test_list),
        ("04-running-parallel", render_running),
        ("05-failure-and-summary", render_failure_and_summary),
        ("06-prove", render_prove),
        ("07-setup-vm-errors", render_setup_vm_errors),
    ];
    for (name, render) in screens {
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
