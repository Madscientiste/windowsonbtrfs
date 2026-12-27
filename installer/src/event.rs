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
                    println!(
                        "  partition {}: {} GB {}",
                        p.number,
                        p.size >> 30,
                        p.content
                    );
                }
                for space in free {
                    println!("  free: {} GB, starts at {}", space.size >> 30, space.start);
                }
            }
            Event::Step { name, number, of } => println!("[{number}/{of}] {name}"),
            Event::Progress { percent } => println!("  {percent} %"),
            Event::Done { seconds } => println!("done in {seconds} s"),
            Event::Error { message } => eprintln!("error: {message}"),
        }
    }
}
