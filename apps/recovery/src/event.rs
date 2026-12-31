use std::io::Write;

use serde::Serialize;

use crate::rules::{Kind, Snapshot};

/// What the program says while it works. Other programs read these names with `--json`.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event<'a> {
    List {
        /// The Windows that runs now is the one that starts by default.
        runs_normal: bool,
        free: u64,
        snapshots: &'a [Snapshot],
    },
    /// The files that are deleted so far.
    Progress {
        files: u64,
    },
    Taken {
        path: String,
    },
    Deleted {
        name: &'a str,
    },
    Kept,
    Error {
        message: String,
    },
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
    format!("{:>6}  {time}  {kind:<21}  {}{running}", s.id, s.label)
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
            snapshots,
        } => {
            let mut lines =
                vec!["    id  taken             kind                   label".to_owned()];
            lines.extend(snapshots.iter().map(|s| describe(s).trim_end().to_owned()));
            if !runs_normal {
                lines.push(
                    "A snapshot was started. To make this Windows the normal one: snapshot keep"
                        .into(),
                );
            }
            lines.push(format!(
                "{:.1} GB free. To go back: restart, and choose Snapshots in the boot menu.",
                *free as f64 / 1e9
            ));
            lines.join("\n")
        }
        Event::Progress { files } => format!("  {files} files deleted"),
        Event::Taken { path } => path.clone(),
        Event::Deleted { name } => format!("deleted {name}"),
        Event::Kept => "kept".into(),
        Event::Error { message } => format!("error: {message}"),
    }
}
