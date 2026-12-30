mod json;
mod plain;
mod record;
mod rich;
pub mod theme;

#[cfg(test)]
mod tests;

use std::io::{IsTerminal, stdout};

pub use record::Recorder;

use crate::event::Event;

/// One way to show what happens.
pub trait Ui {
    fn emit(&self, event: &Event);
}

/// Animations and layout only make sense for a person at a real terminal.
pub fn choose(json: bool) -> Box<dyn Ui> {
    if json {
        Box::new(json::Json)
    } else if stdout().is_terminal() && std::env::var("TERM").ok().as_deref() != Some("dumb") {
        Box::new(rich::Rich::default())
    } else {
        Box::new(plain::Plain::default())
    }
}
