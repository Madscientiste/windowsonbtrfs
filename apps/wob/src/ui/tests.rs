use console::measure_text_width;

use super::{
    Ui,
    rich::Rich,
    theme::{Theme, duration},
    welcome,
};
use crate::{
    commands::status::{DiskStatus, Entry, RunEntry, RunState, StatusReport},
    event::{Check, Event},
    lanes::Slot,
    verdict::{Outcome, Report},
};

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

fn render_running(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    for (task, seconds) in [("test boot", 14), ("test data-drive", 31)] {
        ui.emit(&Event::Started { task });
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
        ui.emit(&Event::Started { task });
        for line in lines {
            ui.emit(&Event::Output { task, line });
        }
        ui.set_elapsed(task, secs);
    }
    ui.snapshot()
}

fn render_failure_and_summary(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    ui.emit(&Event::Started { task: "test boot" });
    ui.emit(&Event::Finished {
        task: "test boot",
        ok: true,
        seconds: 14,
        log: ".lab/logs/boot.log",
        rerun: Some("wob test boot --mine"),
    });
    ui.emit(&Event::Started {
        task: "test power-cut",
    });
    for line in [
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
        rerun: Some("wob test power-cut --mine -- 10"),
    });
    ui.emit(&Event::Started {
        task: "test data-drive",
    });
    ui.emit(&Event::Finished {
        task: "test data-drive",
        ok: true,
        seconds: 31,
        log: ".lab/logs/data.log",
        rerun: Some("wob test data-drive --mine"),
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
fn running_failure_and_summary_fit_60_and_120_columns() {
    for width in [60, 120] {
        let run = render_running(Theme::new(width, false));
        assert_fits(&run, width);
        assert!(run.contains("[PASS]  test boot") && run.contains("test defender"));
        let fail = render_failure_and_summary(Theme::new(width, false));
        assert_fits(&fail, width);
        assert!(
            !fail.contains(".lab/logs/boot.log"),
            "success stays one line"
        );
        assert!(fail.contains("[FAIL]  test power-cut"));
        assert!(fail.contains("file hash mismatch after cut 4"));
        assert_eq!(
            fail.matches("file hash mismatch after cut 4").count(),
            1,
            "complaint must show once"
        );
        assert!(!fail.contains("FAIL: file hash mismatch"), "{fail}");
        assert!(fail.contains("wob test power-cut --mine -- 10"));
        assert!(fail.contains("2 passed, 1 failed, 1 skipped"));
    }
}

fn render_prove(theme: Theme) -> String {
    let ui = Rich::captured(theme);
    ui.emit(&Event::Item {
        kind: "driver",
        name: "old driver",
        summary: "from 656639f, in win11-btrfs-wob-a1b2c3d4",
    });
    ui.emit(&Event::Item {
        kind: "driver",
        name: "new driver",
        summary: "from your files, in win11-btrfs-wob-e5f60718",
    });
    let proven = Report::new(
        "defender",
        &[
            vec![
                (
                    Outcome::Failed("FAIL: Defender missed test virus".into()),
                    ".lab/logs/1735581101-1-defender-old.log".into(),
                ),
                (
                    Outcome::Failed("FAIL: Defender missed test virus".into()),
                    ".lab/logs/1735581130-1-defender-old.log".into(),
                ),
            ],
            vec![
                (
                    Outcome::Passed,
                    ".lab/logs/1735581160-2-defender-new.log".into(),
                ),
                (
                    Outcome::Passed,
                    ".lab/logs/1735581190-2-defender-new.log".into(),
                ),
            ],
            vec![
                (
                    Outcome::Passed,
                    ".lab/logs/1735581220-3-defender-ntfs.log".into(),
                ),
                (
                    Outcome::Passed,
                    ".lab/logs/1735581250-3-defender-ntfs.log".into(),
                ),
            ],
        ],
    );
    let still_fails = Report::new(
        "power-cut",
        &[
            vec![(
                Outcome::Failed("FAIL: file hash mismatch after cut 4".into()),
                ".lab/logs/1735581301-1-power-cut-old.log".into(),
            )],
            vec![(
                Outcome::Failed("FAIL: file hash mismatch after cut 7".into()),
                ".lab/logs/1735581344-2-power-cut-new.log".into(),
            )],
            vec![(
                Outcome::Passed,
                ".lab/logs/1735581380-3-power-cut-ntfs.log".into(),
            )],
        ],
    );
    let unclear = Report::new(
        "hard-cut",
        &[
            vec![(
                Outcome::Failed("FAIL: missing flushed file".into()),
                ".lab/logs/1735581401-1-hard-cut-old.log".into(),
            )],
            vec![(
                Outcome::Unclear("No space left on device".into()),
                ".lab/logs/1735581440-2-hard-cut-new.log".into(),
            )],
        ],
    );
    for report in [&proven, &still_fails, &unclear] {
        ui.emit(&Event::Verdict(report));
    }
    ui.emit(&Event::Summary {
        ok: false,
        message: "1 of 3 proven in 2m 14s",
    });
    ui.snapshot()
}

#[test]
fn prove_table_fits_60_and_120_columns() {
    for width in [60, 120] {
        let out = render_prove(Theme::new(width, false));
        assert_fits(&out, width);
        assert!(out.contains("[PROVEN]      defender") && out.contains("old driver"));
        assert!(out.contains("your driver") && out.contains("NTFS"));
        assert!(out.contains("[FAIL]        power-cut") && out.contains("[UNCLEAR]     hard-cut"));
        assert!(!out.contains("FAIL: Defender"), "{out}");
        assert!(out.contains("Defender missed test virus"), "{out}");
        assert!(out.contains("No space left on device"));
    }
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
        assert!(out.contains("Last 10 runs") && out.contains("[FAIL]  test power-cut"));
    }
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
            let ansi = render(Theme::new(width, true));
            std::fs::write(format!("{dir}/{name}-{tag}.ansi"), ansi).unwrap();
        }
        let nocolor = render(Theme::new(100, false));
        std::fs::write(format!("{dir}/{name}-nocolor.ansi"), nocolor).unwrap();
    }
}
