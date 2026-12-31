//! Everything that happens in a run, in one list with one clock: that of this computer.

use std::{
    fs::File,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::Result;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum From {
    /// `wob` itself, such as "start" or "power cut".
    Host,
    Test,
    /// Anything else on the serial port: the boot loader and the driver.
    Windows,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Moment {
    /// Seconds since the start of the run.
    pub at: f64,
    pub from: From,
    /// The name of the test, when it is from one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub test: String,
    pub text: String,
}

impl Moment {
    pub fn line(&self) -> String {
        let from = match self.from {
            From::Host => "host",
            From::Test => &self.test,
            From::Windows => "windows",
        };
        format!("{:>7.1}  {from:<20} {}", self.at, self.text)
    }
}

/// Keeps the moments in memory and in `timeline.jsonl`, for a look back.
pub struct Timeline {
    start: Instant,
    file: File,
    pub moments: Vec<Moment>,
    /// The number of the last line of the tests, and whether one got lost.
    last: u32,
    lost: bool,
    /// Windows counts from 1 again after a crash.
    pub restarted: bool,
}

impl Timeline {
    pub fn new(run: &Path) -> Result<Self> {
        Ok(Self {
            start: Instant::now(),
            file: File::create(run.join("timeline.jsonl"))?,
            moments: Vec::new(),
            last: 0,
            lost: false,
            restarted: false,
        })
    }

    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    pub fn host(&mut self, text: impl Into<String>) -> Result<&Moment> {
        self.add(From::Host, "", text)
    }

    /// Reads one line of the serial port. A test's line is "WOB NUMBER NAME TEXT".
    pub fn serial(&mut self, line: &str) -> Result<Option<&Moment>> {
        let line = plain(line);
        let line = line.trim();
        if line.is_empty() {
            return Ok(None);
        }
        let words: Vec<_> = line.splitn(4, ' ').collect();
        let number = words.get(1).and_then(|word| word.parse::<u32>().ok());
        let (["WOB", _, name, text], Some(number)) = (&words[..], number) else {
            return self.add(From::Windows, "", line).map(Some);
        };
        self.lost |= number != self.last + 1;
        self.restarted |= number <= self.last;
        self.last = number;
        self.add(From::Test, name, *text).map(Some)
    }

    fn add(&mut self, from: From, test: &str, text: impl Into<String>) -> Result<&Moment> {
        self.moments.push(Moment {
            at: (self.start.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
            from,
            test: test.to_owned(),
            text: text.into(),
        });
        let moment = self.moments.last().expect("it was just added");
        writeln!(self.file, "{}", serde_json::to_string(moment)?)?;
        Ok(moment)
    }

    /// What a test showed. Only a test that ran to its end, with a check that passed, has passed.
    pub fn answer(&self, name: &str) -> Answer {
        let said: Vec<_> = self
            .moments
            .iter()
            .filter(|moment| moment.from == From::Test && moment.test == name)
            .map(|moment| moment.text.as_str())
            .collect();
        if said.is_empty() {
            return Answer::DidNotRun;
        }
        if let Some(fail) = said.iter().find(|text| text.starts_with("FAIL")) {
            return Answer::Failed((*fail).to_owned());
        }
        // "DONE 2": it left two things behind.
        let left = said.last().and_then(|text| text.strip_prefix("DONE "));
        let Some(left) = left else {
            let mut parts = said.iter().filter_map(|text| text.strip_prefix("START "));
            let part = parts.next_back().unwrap_or("its start");
            return Answer::Failed(format!("FAIL Windows or the test stopped during {part}"));
        };
        let count = |word| said.iter().filter(|text| text.starts_with(word)).count();
        // "END Change 3 0": the part's own count of what passed and failed.
        let ends = said.iter().filter_map(|text| text.strip_prefix("END "));
        let numbers = |end: &str| -> Vec<usize> { end.split(' ').flat_map(str::parse).collect() };
        let ends: Vec<_> = ends.map(numbers).collect();
        if ends.len() < count("START ") {
            return Answer::Failed("FAIL a part of the test died without a word".into());
        }
        if left != "0" || ends.iter().any(|end| end.get(1) > Some(&0)) {
            return Answer::Failed("FAIL it counted a failure, and that line got lost".into());
        }
        let passes = count("PASS");
        let counted: usize = ends.iter().filter_map(|end| end.first()).sum();
        let clean = ends.iter().all(|end| end.get(1) == Some(&0));
        if self.lost || counted != passes || !clean {
            Answer::Unclear("unclear: a line of the serial port got lost".into())
        } else if passes == 0 {
            Answer::Unclear("unclear: it checked nothing".into())
        } else {
            Answer::Passed
        }
    }
}

/// The boot loader clears the screen and moves the cursor: "ESC [ 2 J". That is not text.
fn plain(line: &str) -> String {
    let mut text = String::new();
    let mut chars = line.chars();
    while let Some(char) = chars.next() {
        if char == '\u{1b}' {
            if chars.next() == Some('[') {
                chars.by_ref().find(char::is_ascii_alphabetic);
            }
        } else if !char.is_control() {
            text.push(char);
        }
    }
    text
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Passed,
    Failed(String),
    Unclear(String),
    DidNotRun,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(lines: &[&str]) -> Answer {
        let run = tempfile::tempdir().unwrap();
        let mut timeline = Timeline::new(run.path()).unwrap();
        for (index, line) in lines.iter().enumerate() {
            let line = format!("WOB {} a {line}", index + 1);
            timeline.serial(&line).unwrap();
        }
        timeline.answer("a")
    }

    #[test]
    fn only_a_whole_test_passes() {
        assert_eq!(answer(&[]), Answer::DidNotRun);
        let good = ["START Change", "PASS one", "END Change 1 0", "DONE 0"];
        assert_eq!(answer(&good), Answer::Passed);
        let failed = |lines: &[&str]| matches!(answer(lines), Answer::Failed(_));
        assert!(failed(&good[..3]), "Windows stopped");
        assert!(failed(&["START Change", "PASS one", "DONE 0"]));
        assert!(failed(&["START Change", "FAIL two", "DONE 0"]));
        // The line of the failure got lost, but not its count.
        assert!(failed(&[
            "START Change",
            "PASS one",
            "END Change 1 1",
            "DONE 0"
        ]));
        assert!(failed(&[
            "START Change",
            "PASS one",
            "END Change 1 0",
            "DONE 1"
        ]));
    }

    #[test]
    fn a_lost_line_is_no_answer() {
        for end in ["END Change 0 0", "END Change 2 0", "END Change 1"] {
            let lost = answer(&["START Change", "PASS one", end, "DONE 0"]);
            assert!(matches!(lost, Answer::Unclear(_)));
        }

        let run = tempfile::tempdir().unwrap();
        let mut timeline = Timeline::new(run.path()).unwrap();
        for line in [
            "WOB 1 a START Change",
            "\u{1b}[2J\u{1b}[01;01H\u{1b}[=3hdriver: hello",
            "WOB 3 a PASS one",
            "WOB 4 a END Change 1 0",
            "WOB 5 a DONE 0",
        ] {
            timeline.serial(line).unwrap();
        }
        assert!(matches!(timeline.answer("a"), Answer::Unclear(_)));
        assert_eq!(timeline.moments[1].from, From::Windows);
        assert_eq!(timeline.moments[1].text, "driver: hello");
    }
}
