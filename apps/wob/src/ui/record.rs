use std::cell::RefCell;

use super::Ui;
use crate::event::Event;

/// Shows nothing, and keeps what a script said. For scripts that run side by side.
#[derive(Default)]
pub struct Recorder {
    lines: RefCell<Vec<String>>,
    log: RefCell<String>,
}

impl Recorder {
    pub fn lines(&self) -> Vec<String> {
        self.lines.borrow().clone()
    }

    pub fn log(&self) -> String {
        self.log.borrow().clone()
    }
}

impl Ui for Recorder {
    fn emit(&self, event: &Event) {
        match event {
            Event::Output { line, .. } => self.lines.borrow_mut().push((*line).to_owned()),
            Event::Finished { log, .. } => *self.log.borrow_mut() = (*log).to_owned(),
            _ => {}
        }
    }
}
