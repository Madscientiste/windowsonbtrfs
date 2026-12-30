use std::sync::Mutex;

use super::Ui;
use crate::event::Event;

/// Shows nothing, and keeps what a script said. For `prove` and background builds.
#[derive(Default)]
pub struct Recorder {
    lines: Mutex<Vec<String>>,
    log: Mutex<String>,
}

impl Recorder {
    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    pub fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }
}

impl Ui for Recorder {
    fn emit(&self, event: &Event) {
        match event {
            Event::Output { line, .. } => self.lines.lock().unwrap().push((*line).to_owned()),
            Event::Finished { log, .. } => *self.log.lock().unwrap() = (*log).to_owned(),
            _ => {}
        }
    }
}
