use std::io::Write;

use serde::Serialize;

use crate::rules::{Keep, Kind, Snapshot};

/// What the program says while it works. Other programs read these names with `--json`.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event<'a> {
    List {
        /// Of the release that this program comes from.
        version: Option<&'static str>,
        /// The Windows that runs now is the one that starts by default.
        runs_normal: bool,
        free: u64,
        size: u64,
        #[serde(flatten)]
        settings: Settings,
        /// Daily snapshots are on, but the disk is too full for them.
        paused: bool,
        /// The build of the boot loader that started this Windows. An older one doesn't say it.
        loader: Option<String>,
        /// What that boot loader can do, one bit each. See `once.rs`.
        loader_can: u32,
        can_start_once: bool,
        /// An update or a program waits for a restart.
        restart_waits: bool,
        snapshots: &'a [Snapshot],
    },
    /// The files that are deleted so far.
    Progress {
        files: u64,
    },
    /// The number is read back from the disk, so the snapshot is really there.
    Taken {
        id: u64,
        name: String,
        path: String,
    },
    Deleted {
        name: &'a str,
    },
    /// A daily one got a name, and is no daily one any more.
    Named {
        id: u64,
        name: String,
    },
    Kept,
    /// The PC restarts now, unless a program or the user stops it.
    Restarting,
    /// The daily run took nothing, and why.
    Skipped {
        reason: &'static str,
    },
    Settings(Settings),
    Error {
        message: String,
    },
}

#[derive(Clone, Copy, Serialize)]
pub struct Settings {
    /// Windows takes one snapshot each day.
    pub daily: bool,
    #[serde(flatten)]
    pub keep: Keep,
}

pub struct Reporter {
    pub json: bool,
}

fn describe(s: &Snapshot) -> String {
    let kind = match s.kind {
        Kind::First => "Windows",
        Kind::Copy => "copy that was started",
        Kind::Daily => "daily",
        Kind::ByHand => "by hand",
        Kind::HalfDeleted => "half deleted",
    };
    let time = s.taken.map_or_else(|| "-".repeat(16), |t| t.to_string());
    let running = if s.running { "  (runs now)" } else { "" };
    let ours = if s.ours {
        ""
    } else {
        "  (made by another user)"
    };
    format!(
        "{:>6}  {time}  {kind:<21}  {}{running}{ours}",
        s.id, s.label
    )
}

impl Reporter {
    /// Nobody may be reading any more, and that must not stop a deletion halfway.
    pub fn say(&self, event: &Event) {
        let text = if self.json {
            serde_json::to_string(event).expect("events are plain data")
        } else {
            in_words(event)
        };
        let _ = match event {
            Event::Error { .. } if !self.json => writeln!(std::io::stderr(), "{text}"),
            _ => writeln!(std::io::stdout(), "{text}"),
        };
    }
}

fn in_words(event: &Event) -> String {
    match event {
        Event::List {
            runs_normal,
            free,
            paused,
            snapshots,
            ..
        } => {
            let mut lines =
                vec!["    id  taken             kind                   label".to_owned()];
            lines.extend(snapshots.iter().map(|s| describe(s).trim_end().to_owned()));
            if !runs_normal {
                lines.push(
                    "A snapshot was started. To make this Windows the normal one: wob-snapshot keep"
                        .into(),
                );
            }
            if *paused {
                lines.push("The daily snapshots wait until 10 GB are free.".into());
            }
            lines.push(format!(
                "{:.1} GB free. To go back: restart, and choose Snapshots in the boot menu.",
                *free as f64 / 1e9
            ));
            lines.join("\n")
        }
        Event::Progress { files } => format!("  {files} files deleted"),
        Event::Taken { path, .. } => path.clone(),
        Event::Deleted { name } => format!("deleted {name}"),
        Event::Named { name, .. } => format!("named {name}, and it stays"),
        Event::Kept => "kept".into(),
        Event::Restarting => "the PC restarts, and starts the snapshot once".into(),
        Event::Skipped { reason } => format!("no daily snapshot: {reason}"),
        Event::Settings(s) => {
            let daily = if s.daily { "on" } else { "off" };
            let Keep {
                daily: days,
                weekly,
                monthly,
            } = s.keep;
            format!(
                "daily snapshots: {daily}, the last {days} stay. Before those, one of each week: {weekly}, and of each month: {monthly}"
            )
        }
        Event::Error { message } => format!("error: {message}"),
    }
}
