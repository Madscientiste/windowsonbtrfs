use serde::Serialize;

use crate::rules::State;

/// What the program says while it works. Other programs read these names with `--json`.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event<'a> {
    Show {
        #[serde(flatten)]
        state: &'a State,
        free_after: u64,
        smallest: u64,
    },
    Step {
        name: &'a str,
    },
    /// How far the driver is with moving data during a shrink.
    Progress {
        chunks_left: u64,
        chunks: u64,
    },
    Done {
        file_system: u64,
        partition: u64,
    },
    Error {
        message: String,
    },
}

pub struct Reporter {
    pub json: bool,
}

fn size(bytes: u64) -> String {
    format!(
        "{:.1} GiB ({bytes} bytes)",
        bytes as f64 / f64::from(1 << 30)
    )
}

impl Reporter {
    pub fn show(&self, state: &State) {
        self.say(&Event::Show {
            state,
            free_after: state.free_after(),
            smallest: state.smallest(),
        });
    }

    pub fn say(&self, event: &Event) {
        if self.json {
            println!(
                "{}",
                serde_json::to_string(event).expect("events are plain data")
            );
            return;
        }
        match event {
            Event::Show {
                state,
                free_after,
                smallest,
            } => {
                println!(
                    "{} is btrfs on disk {}, partition {}",
                    state.drive, state.disk, state.partition.number
                );
                println!("  file system:    {}", size(state.file_system));
                println!("  partition:      {}", size(state.partition.size));
                println!("  free behind it: {}", size(*free_after));
                println!("  data:           {}", size(state.used));
                println!("  smallest size:  {}", size(*smallest));
                println!(
                    "    (a shrink below it can't work; above it, it can still fail, and then nothing changes)"
                );
            }
            Event::Step { name } => println!("{name}"),
            Event::Progress {
                chunks_left,
                chunks,
            } => {
                println!("  moving data: {chunks_left} of {chunks} pieces left");
            }
            Event::Done {
                file_system,
                partition,
            } => println!(
                "done: the file system is {}, its partition {}",
                size(*file_system),
                size(*partition)
            ),
            Event::Error { message } => eprintln!("error: {message}"),
        }
    }
}
