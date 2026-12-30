mod json;
mod plain;
mod prove;
mod record;
mod rich;
mod status;
pub mod theme;
pub mod welcome;

#[cfg(test)]
mod tests;

use std::io::{IsTerminal, stdout};

pub use record::Recorder;

use crate::event::Event;

/// One way to show what happens.
pub trait Ui: Send + Sync {
    fn emit(&self, event: &Event);
}

/// Animations and layout only make sense for a person at a terminal.
pub fn choose(json: bool) -> Box<dyn Ui> {
    if json {
        Box::new(json::Json)
    } else if stdout().is_terminal() {
        Box::new(rich::Rich::default())
    } else {
        Box::new(plain::Plain::default())
    }
}
