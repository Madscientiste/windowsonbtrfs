use std::cell::RefCell;

use super::Ui;
use crate::event::Event;

/// Shows nothing, and keeps what a script said. For scripts that run side by side.
#[derive(Default)]
pub struct Recorder {
    said: RefCell<Vec<Said>>,
}

enum Said {
    Started(String),
    Output(String),
    Finished {
        task: String,
        ok: bool,
        seconds: u64,
        log: String,
    },
}

impl Recorder {
    pub fn lines(&self) -> Vec<String> {
        let line = |said: &Said| match said {
            Said::Output(line) => Some(line.clone()),
            _ => None,
        };
        self.said.borrow().iter().filter_map(line).collect()
    }

    pub fn log(&self) -> String {
        let log = |said: &Said| match said {
            Said::Finished { log, .. } => Some(log.clone()),
            _ => None,
        };
        self.said
            .borrow()
            .iter()
            .rev()
            .find_map(log)
            .unwrap_or_default()
    }

    /// Shows it all, as if it happened now.
    pub fn show(&self, ui: &dyn Ui) {
        for said in self.said.borrow().iter() {
            ui.emit(&match said {
                Said::Started(task) => Event::Started { task },
                Said::Output(line) => Event::Output { line },
                Said::Finished {
                    task,
                    ok,
                    seconds,
                    log,
                } => Event::Finished {
                    task,
                    ok: *ok,
                    seconds: *seconds,
                    log,
                },
            });
        }
    }
}

impl Ui for Recorder {
    fn emit(&self, event: &Event) {
        let said = match *event {
            Event::Started { task } => Said::Started(task.into()),
            Event::Output { line } => Said::Output(line.into()),
            Event::Finished {
                task,
                ok,
                seconds,
                log,
            } => Said::Finished {
                task: task.into(),
                ok,
                seconds,
                log: log.into(),
            },
            _ => return,
        };
        self.said.borrow_mut().push(said);
    }
}
