use std::io::{self, Write};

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

    /// Nobody may be reading any more, and that must not stop a resize halfway.
    pub fn say(&self, event: &Event) {
        let _ = self.write(event);
    }

    fn write(&self, event: &Event) -> io::Result<()> {
        let mut out = io::stdout();
        if self.json {
            let line = serde_json::to_string(event).expect("events are plain data");
            return writeln!(out, "{line}");
        }
        match event {
            Event::Show {
                state,
                free_after,
                smallest,
            } => {
                writeln!(
                    out,
                    "{} is btrfs on disk {}, partition {}",
                    state.drive, state.disk, state.partition.number
                )?;
                writeln!(out, "  file system:    {}", size(state.file_system))?;
                writeln!(out, "  partition:      {}", size(state.partition.size))?;
                writeln!(out, "  free behind it: {}", size(*free_after))?;
                writeln!(out, "  data:           {}", size(state.used))?;
                writeln!(out, "  smallest size:  {}", size(*smallest))?;
                writeln!(
                    out,
                    "    (a shrink below it can't work; above it, it can still fail, and then nothing changes)"
                )
            }
            Event::Step { name } => writeln!(out, "{name}"),
            Event::Progress {
                chunks_left,
                chunks,
            } => {
                writeln!(out, "  moving data: {chunks_left} of {chunks} pieces left")
            }
            Event::Done {
                file_system,
                partition,
            } => writeln!(
                out,
                "done: the file system is {}, its partition {}",
                size(*file_system),
                size(*partition)
            ),
            Event::Error { message } => writeln!(io::stderr(), "error: {message}"),
        }
    }
}
