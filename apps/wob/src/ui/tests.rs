use console::measure_text_width;

use super::{
    Ui,
    rich::Rich,
    theme::{Badge, Theme, duration},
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
                    Outcome::Unclear("QEMU exit 137 (124 means the run timed out)".into()),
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
    for line in text.lines() {
        let got = measure_text_width(line);
        assert!(
            got <= width,
            "line exceeded {width} columns ({got}): {line:?}"
        );
    }
    assert!(!text.contains('\x1b'));
}

#[test]
fn live_and_failure_screens_fit_60_and_120_columns() {
    for width in [60, 120] {
        let list = render_test_list(Theme::new(width, false));
        assert_fits(&list, width);
        assert!(list.contains("quick  No VM") && list.contains("shrink-while-reading"));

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
        ui.emit(&Event::Summary {
            ok: false,
            message: "1 passed, 1 failed: power-cut",
        });
        let text = ui.snapshot();
        assert_fits(&text, width);
        assert!(!text.contains(".lab/logs/ok.log") && text.contains("... 3 earlier lines in log"));
        assert!(
            text.contains("file hash mismatch after cut 4") && !text.contains("FAIL: file hash")
        );
        assert!(text.contains("1 passed, 1 failed: power-cut") && text.contains("Failed:"));
    }
}

#[test]
fn prove_screen_fits_60_and_120_columns() {
    for width in [60, 120] {
        let text = render_prove(Theme::new(width, false));
        assert_fits(&text, width);
        assert!(text.contains("[PROVEN]      rename-across-dirs"));
        assert!(text.contains("[FAIL]        power-cut"));
        assert!(text.contains("[UNCLEAR]     defender"));
        assert!(
            text.contains("FAIL 2/3") && text.contains("PASS 3/3") && text.contains("UNCLEAR 1/2")
        );
        assert!(text.contains("QEMU exit 137") && !text.contains("FAIL: file hash"));
        assert!(
            text.contains("cargo wob prove power-cut")
                && text.contains("--before main")
                && text.contains("--times 3")
        );
        if width == 120 {
            assert!(text.contains("cargo wob prove power-cut --ntfs --before main --times 3"));
        }
    }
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
    ui.emit(&Event::Hint { text: "wob setup" });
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
        text: "wob test boot --vm win11-btrfs",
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
        let s = render_setup_vm_errors(Theme::new(width, false));
        assert_fits(&s, width);
        assert!(s.contains("[ OK ]") && s.contains("[WARN]") && s.contains("[FAIL]"));
        assert!(
            s.contains("next  wob setup") && s.contains("next  wob test boot --vm win11-btrfs")
        );
        assert!(s.contains("next  wob vm list"));
    }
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
}

fn render_running(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    for (task, seconds) in [("test boot", 14), ("test data-drive", 31)] {
        ui.emit(&Event::Started {
            task,
            log: ".lab/logs/ok.log",
        });
        ui.emit(&Event::Finished {
            task,
            ok: true,
            seconds,
            log: ".lab/logs/ok.log",
            rerun: None,
        });
    }
    for (task, secs, lines) in [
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
    ] {
        ui.emit(&Event::Started {
            task,
            log: ".lab/logs/run.log",
        });
        for line in lines {
            ui.emit(&Event::Output { task, line });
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
