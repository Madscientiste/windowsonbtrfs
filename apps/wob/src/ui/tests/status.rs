use super::*;
use crate::{
    commands::status::{DiskStatus, Entry, RunEntry, RunState, StatusReport},
    lanes::Slot,
    ui::status,
};

pub fn render_status(theme: Theme) -> String {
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
    let rendered = status::render(&Theme::new(100, true), &dirty).join("\n");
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
    let plain = status::render_plain(&dirty).join("\n");
    assert!(
        plain.contains("running: wob test h -- one two red (pid 42)")
            && plain.contains("waiting: wob test q -- bad line")
            && !plain.contains('\x1b')
            && !plain.contains('\x07'),
        "{plain:?}"
    );
}
