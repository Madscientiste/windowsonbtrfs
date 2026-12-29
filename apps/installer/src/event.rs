use std::path::PathBuf;

use serde::Serialize;

use crate::plan::{Disk, Space};

/// What the program says while it works. The stick's screens read these names with `--json`.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event<'a> {
    Disk {
        #[serde(flatten)]
        disk: &'a Disk,
        free: Vec<Space>,
    },
    Step {
        name: &'a str,
        number: usize,
        of: usize,
    },
    /// How far the current step is.
    Progress {
        percent: u32,
    },
    Done {
        seconds: u64,
    },
    /// The old partition table is back. `before` is a copy of the one that it replaced.
    Restored {
        before: Option<PathBuf>,
    },
    Error {
        message: String,
    },
}

pub struct Reporter {
    pub json: bool,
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
            Event::Disk { disk, free } => {
                println!(
                    "disk {}: {}, {} GB{}",
                    disk.number,
                    disk.model,
                    disk.size >> 30,
                    if disk.is_stick {
                        " (the USB stick)"
                    } else {
                        ""
                    }
                );
                for p in &disk.partitions {
                    let label = match (&*p.label, &*p.name) {
                        ("", "") => String::new(),
                        ("", name) | (name, _) => format!("\"{name}\""),
                    };
                    let size = match p.size >> 30 {
                        0 => format!("{} MB", p.size >> 20),
                        size => format!("{size} GB"),
                    };
                    let about = [&*size, &label, &p.content, &p.purpose]
                        .into_iter()
                        .filter(|text| !text.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("  partition {}: {about}", p.number);
                }
                for space in free {
                    println!("  free: {} GB, starts at {}", space.size >> 30, space.start);
                }
            }
            Event::Step { name, number, of } => println!("[{number}/{of}] {name}"),
            Event::Progress { percent } => println!("  {percent} %"),
            Event::Done { seconds } => println!("done in {seconds} s"),
            Event::Restored { before } => {
                println!("the old partition table is back");
                if let Some(before) = before {
                    println!("the one from just before is in {}", before.display());
                }
            }
            Event::Error { message } => eprintln!("error: {message}"),
        }
    }
}
