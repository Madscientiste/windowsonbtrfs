//! Every screen, also as files to look at: `WOB_DUMP_DIR=DIR cargo test -p wob -- --ignored dump_screens`.

use super::*;
use crate::{event::Check, ui::welcome};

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
        text: "tools/wob setup",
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
        text: "tools/wob test boot --vm win11-btrfs",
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
        assert!(w.contains("wob status"), "{w}");
        let s = render_setup_vm_errors(Theme::new(width, false));
        assert_fits(&s, width);
        assert!(s.contains("[ OK ]") && s.contains("[WARN]") && s.contains("[FAIL]"));
        assert!(
            s.contains("next  tools/wob setup")
                && s.contains("next  tools/wob test boot --vm win11-btrfs")
        );
        assert!(s.contains("next  tools/wob vm list"));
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

#[test]
fn a_full_disk_leads_to_the_status() {
    for message in [
        "only 3 GB is free on the disk of .lab, and a run needs 25 GB: remove old files first",
        "the lab and its folders hold 190 GB, over the limit of 180 GB: remove old files first",
    ] {
        let ui = Rich::captured(Theme::new(100, false));
        let message = message.into();
        ui.emit(&Event::Error { message });
        assert!(ui.snapshot().contains("next  tools/wob status"));
    }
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
            no_result: false,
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
        rerun: Some("tools/wob test boot --mine"),
    });
    ui.emit(&Event::Finished {
        task: "test boot",
        ok: true,
        no_result: false,
        seconds: 14,
        log: ".lab/logs/boot.log",
        rerun: Some("tools/wob test boot --mine"),
    });
    ui.emit(&Event::Started {
        task: "test power-cut",
        log: ".lab/logs/1735581024-3-test-power-cut.log",
        rerun: Some("tools/wob test power-cut --mine -- 10"),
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
        no_result: false,
        seconds: 48,
        log: ".lab/logs/1735581024-3-test-power-cut.log",
        rerun: Some("tools/wob test power-cut --mine -- 10"),
    });
    ui.emit(&Event::Started {
        task: "test data-drive",
        log: ".lab/logs/data.log",
        rerun: Some("tools/wob test data-drive --mine"),
    });
    ui.emit(&Event::Finished {
        task: "test data-drive",
        ok: true,
        no_result: false,
        seconds: 31,
        log: ".lab/logs/data.log",
        rerun: Some("tools/wob test data-drive --mine"),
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
        ("02-status", status::render_status),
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
