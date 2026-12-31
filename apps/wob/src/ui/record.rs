use std::sync::Mutex;

use super::Ui;
use crate::event::Event;

/// Keeps what a script said, for a command that judges it. Only a wait for a place is shown, on the screen `beside` it.
#[derive(Default)]
pub struct Recorder<'a> {
    lines: Mutex<Vec<String>>,
    log: Mutex<String>,
    beside: Option<&'a dyn Ui>,
}

impl<'a> Recorder<'a> {
    pub fn beside(ui: &'a dyn Ui) -> Self {
        Self {
            beside: Some(ui),
            ..Self::default()
        }
    }

    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    pub fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }
}

impl Ui for Recorder<'_> {
    fn emit(&self, event: &Event) {
        match event {
            Event::Output { line, .. } => self.lines.lock().unwrap().push((*line).to_owned()),
            Event::Finished { log, .. } => *self.log.lock().unwrap() = (*log).to_owned(),
            Event::Item { kind: "queue", .. } => {
                if let Some(ui) = self.beside {
                    ui.emit(event);
                }
            }
            _ => {}
        }
    }
}
