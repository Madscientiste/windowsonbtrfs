mod json;
mod plain;
mod record;
mod rich;

use std::io::{IsTerminal, stdout};

pub use record::{Recorder, Waiting};

use crate::event::Event;

/// One way to show what happens.
pub trait Ui {
    fn emit(&self, event: &Event);
}

/// Animations only make sense for a person at a terminal.
pub fn choose(json: bool) -> Box<dyn Ui> {
    if json {
        Box::new(json::Json)
    } else if stdout().is_terminal() && console::Term::stdout().features().colors_supported() {
        Box::new(rich::Rich::default())
    } else {
        Box::new(plain::Plain)
    }
}

fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        _ => format!("{}m {:02}s", seconds / 60, seconds % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::duration;

    #[test]
    fn durations_are_short() {
        assert_eq!(duration(9), "9s");
        assert_eq!(duration(60), "1m 00s");
        assert_eq!(duration(754), "12m 34s");
    }
}
