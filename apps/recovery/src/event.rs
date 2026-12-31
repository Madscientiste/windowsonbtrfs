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
    Taken {
        path: String,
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
    };
    let time = s.taken.map_or_else(|| "-".repeat(16), |t| t.to_string());
    let running = if s.running { "  (runs now)" } else { "" };
    format!("{:>6}  {time}  {kind:<21}  {}{running}", s.id, s.label)
}

impl Reporter {
    pub fn say(&self, event: &Event) {
        if self.json {
            println!(
                "{}",
                serde_json::to_string(event).expect("events are plain data")
            );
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
            Event::Taken { path } => println!("{path}"),
            Event::Kept => println!("kept"),
            Event::Error { message } => eprintln!("error: {message}"),
        }
    }
}
