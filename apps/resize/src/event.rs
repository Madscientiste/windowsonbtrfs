use std::io::Write;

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
        Event::Show {
            state,
            free_after,
            smallest,
        } => format!(
            "{} is btrfs on disk {}, partition {}
  file system:    {}
  partition:      {}
  free behind it: {}
  data:           {}
  smallest size:  {}
    (a shrink below it can't work; above it, it can still fail, and then nothing changes)",
            state.drive,
            state.disk,
            state.partition.number,
            size(state.file_system),
            size(state.partition.size),
            size(*free_after),
            size(state.used),
            size(*smallest)
        ),
        Event::Step { name } => name.to_string(),
        Event::Progress {
            chunks_left,
            chunks,
        } => format!("  moving data: {chunks_left} of {chunks} pieces left"),
        Event::Done {
            file_system,
            partition,
        } => format!(
            "done: the file system is {}, its partition {}",
            size(*file_system),
            size(*partition)
        ),
        Event::Error { message } => format!("error: {message}"),
    }
}
