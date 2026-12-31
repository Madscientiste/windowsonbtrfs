use serde::Serialize;

/// What the program says while it works. Other programs read these names with `--json`.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Taken { path: String },
    Kept,
    Error { message: String },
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
            Event::Taken { path } => println!("{path}"),
            Event::Kept => println!("kept"),
            Event::Error { message } => eprintln!("error: {message}"),
        }
    }
}
