mod json;
mod plain;
mod record;
mod rich;

use std::io::{IsTerminal, stdout};

pub use record::Recorder;

use crate::{
    event::Event,
    verdict::{Runs, Verdict},
};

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

/// One line for the test, and one for each log that is worth reading.
fn verdict_lines(
    test: &str,
    verdict: Verdict,
    before: &Runs,
    now: &Runs,
    ntfs: Option<&Runs>,
) -> Vec<String> {
    let sides = [
        ("before", Some(before)),
        ("now", Some(now)),
        ("on NTFS", ntfs),
    ];
    let sides = || {
        sides
            .iter()
            .filter_map(|(name, runs)| Some((name, (*runs)?)))
    };
    let told: Vec<_> = sides()
        .map(|(name, runs)| format!("{name}: {}", runs.text()))
        .collect();
    let mut lines = vec![format!("{test}: {}. {}", verdict.text(), told.join(", "))];
    if verdict != Verdict::Proven {
        lines.extend(sides().map(|(name, runs)| format!("  log {name}: {}", runs.log)));
    }
    lines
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
