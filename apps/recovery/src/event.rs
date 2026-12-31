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
        freed: u64,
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
    pub fn say(&self, event: &Event) {
        if self.json {
            let line = serde_json::to_string(event).expect("events are plain data");
            // Nobody may be reading any more, and that must not stop a deletion halfway.
            let _ = writeln!(std::io::stdout(), "{line}");
            return;
        }
        match event {
            Event::List {
                runs_normal,
                free,
                snapshots,
            } => {
                println!("    id  taken             kind                   label");
                for s in *snapshots {
                    println!("{}", describe(s).trim_end());
                }
                if !runs_normal {
                    println!(
                        "A snapshot was started. To make this Windows the normal one: snapshot keep"
                    );
                }
                println!(
                    "{:.1} GB free. To go back: restart, and choose Snapshots in the boot menu.",
                    *free as f64 / 1e9
                );
            }
            Event::Progress { files } => println!("  {files} files deleted"),
            Event::Taken { path } => println!("{path}"),
            Event::Deleted { name, freed } => {
                println!("deleted {name}: {:.1} GB more free", *freed as f64 / 1e9)
            }
            Event::Kept => println!("kept"),
            Event::Error { message } => eprintln!("error: {message}"),
        }
    }
}
