mod advice;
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

pub(crate) fn use_rich(stdout_tty: bool, term: Option<&str>) -> bool {
    stdout_tty && term != Some("dumb")
}

/// Animations and layout only make sense for a person at a real terminal.
pub fn choose(json: bool) -> Box<dyn Ui> {
    if json {
        Box::new(json::Json)
    } else if use_rich(
        stdout().is_terminal(),
        std::env::var("TERM").ok().as_deref(),
    ) {
        Box::new(rich::Rich::default())
    } else {
        Box::new(plain::Plain::default())
    }
}
