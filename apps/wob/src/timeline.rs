//! Everything that happens in a run, in one list with one clock: that of this computer.

use std::{
    fs::File,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum From {
    /// `wob` itself, such as "start" or "power cut".
    Host,
    Test,
    /// A script on Linux that looks at the disk of a test.
    Linux,
    /// Anything else on the serial port: the boot loader and the driver.
    Windows,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// Seconds since the start of the run.
    pub at: f64,
    pub from: From,
    /// The name of the test, when it is from one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub test: String,
    pub text: String,
    /// Only the first moment has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
}

/// What `wob replay` needs to do the same again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub vm: String,
    pub seed: u32,
    /// The name of each test and its seconds, in their order.
    pub tests: Vec<(String, u64)>,
}

pub const POWER_CUT: &str = "power cut";

impl Moment {
    pub fn line(&self) -> String {
        let from = match self.from {
            From::Host => "host",
            From::Test | From::Linux => &self.test,
            From::Windows => "windows",
        };
        format!("{:>7.1}  {from:<20} {}", self.at, self.text)
    }
}

/// Keeps the moments in memory and in `timeline.jsonl`, for `wob replay`.
pub struct Timeline {
    start: Instant,
    file: File,
    pub moments: Vec<Moment>,
    /// The number of the last line of the tests, and whether one got lost.
    last: u32,
    pub lost: bool,
}

impl Timeline {
    pub fn new(run: &Path) -> Result<Self> {
        Ok(Self {
            start: Instant::now(),
            file: File::create(run.join("timeline.jsonl"))?,
            moments: Vec::new(),
            last: 0,
            lost: false,
        })
    }

    /// The first moment.
    pub fn start(&mut self, plan: Plan) -> Result<&Moment> {
        let names: Vec<_> = plan.tests.iter().map(|test| test.0.as_str()).collect();
        let (vm, seed) = (&plan.vm, plan.seed);
        let text = format!("start of {vm}, seed {seed}, tests: {}", names.join(", "));
        self.add(From::Host, "", text, Some(plan))
    }

    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    pub fn host(&mut self, text: impl Into<String>) -> Result<&Moment> {
        self.add(From::Host, "", text, None)
    }

    /// Reads one line of the serial port. A test's line is "WOB NUMBER NAME TEXT".
    pub fn serial(&mut self, line: &str) -> Result<Option<&Moment>> {
        let line = plain(line);
        let line = line.trim();
        if line.is_empty() {
            return Ok(None);
        }
        let mut words = line.splitn(4, ' ');
        let test = match (words.next(), words.next(), words.next(), words.next()) {
            (Some("WOB"), Some(number), Some(name), Some(text)) => number
                .parse()
                .ok()
                .map(|number: u32| (number, name.to_owned(), text.to_owned())),
            _ => None,
        };
        let Some((number, name, text)) = test else {
            return self.add(From::Windows, "", line, None).map(Some);
        };
        self.lost |= number != self.last + 1;
        self.last = number;
        self.add(From::Test, &name, text, None).map(Some)
    }

    fn add(
        &mut self,
        from: From,
        test: &str,
        text: impl Into<String>,
        plan: Option<Plan>,
    ) -> Result<&Moment> {
        self.moments.push(Moment {
            at: (self.start.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
            from,
            test: test.to_owned(),
            text: text.into(),
            plan,
        });
        let moment = self.moments.last().expect("it was just added");
        writeln!(self.file, "{}", serde_json::to_string(moment)?)?;
        Ok(moment)
    }

    pub fn linux(&mut self, test: &str, text: &str) -> Result<&Moment> {
        self.add(From::Linux, test, text, None)
    }

    /// Windows starts again, and its tests count their lines from 1.
    pub fn new_start(&mut self) {
        self.last = 0;
    }

    /// What a test called safe so far. After a power cut, it must still be there.
    pub fn safe(&self, name: &str) -> Vec<&str> {
        let said = self.moments.iter().filter(|moment| moment.test == name);
        said.filter_map(|moment| moment.text.strip_prefix("SAFE "))
            .collect()
    }

    pub fn answer(&self, name: &str) -> Answer {
        answer(&self.moments, name, self.lost)
    }
}

/// What a test showed. Only a test that ran to its end, with a check that passed, has passed.
pub fn answer(moments: &[Moment], name: &str, lost: bool) -> Answer {
    let about = || moments.iter().filter(|moment| moment.test == name);
    let mut texts = about().map(|moment| &moment.text);
    if let Some(fail) = texts.find(|text| text.starts_with("FAIL")) {
        return Answer::Failed(fail.clone());
    }
    let said: Vec<_> = about()
        .filter(|moment| moment.from == From::Test)
        .map(|moment| moment.text.as_str())
        .collect();
    if said.is_empty() {
        return Answer::DidNotRun;
    }
    if said.last() != Some(&"DONE") {
        let part = said
            .iter()
            .rev()
            .find_map(|text| text.strip_prefix("START "));
        let part = part.unwrap_or("its start");
        return Answer::Failed(format!("FAIL Windows or the test stopped during {part}"));
    }
    let count = |word| said.iter().filter(|text| text.starts_with(word)).count();
    // "END Change 3 0": the part's own count of what passed and failed.
    let ends = said.iter().filter_map(|text| text.strip_prefix("END "));
    let numbers = |end: &str| {
        end.split(' ')
            .filter_map(|word| word.parse().ok())
            .collect()
    };
    let ends: Vec<Vec<usize>> = ends.map(numbers).collect();
    // A power cut always comes during "Change", which then can't tell its end.
    let cut = moments.iter().any(|moment| moment.text == POWER_CUT);
    let open = if cut { count("START Change") } else { 0 };
    if ends.len() + open < count("START ") {
        return Answer::Failed("FAIL a part of the test died without a word".into());
    }
    let passes = count("PASS");
    let counted: usize = ends.iter().filter_map(|end| end.first()).sum();
    let clean = ends.iter().all(|end| end.get(1) == Some(&0));
    if lost || counted != passes || !clean {
        Answer::Unclear("a line of the serial port got lost".into())
    } else if passes == 0 {
        Answer::Failed("FAIL it checked nothing".into())
    } else {
        Answer::Passed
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
            timeline
                .serial(&format!("WOB {} a {line}", index + 1))
                .unwrap();
        }
        timeline.answer("a")
    }

    #[test]
    fn only_a_whole_test_passes() {
        let good = ["START Change", "PASS one", "END Change 1 0", "DONE"];
        assert_eq!(answer(&good), Answer::Passed);
        assert_eq!(answer(&[]), Answer::DidNotRun);
        let failed = |lines: &[&str]| matches!(answer(lines), Answer::Failed(_));
        assert!(failed(&good[..3]), "Windows stopped");
        assert!(
            failed(&["START Change", "PASS one", "DONE"]),
            "the part died"
        );
        assert!(failed(&["START Change", "END Change 0 0", "DONE"]));
        assert!(failed(&[
            "START Change",
            "FAIL two",
            "END Change 0 1",
            "DONE"
        ]));
    }

    #[test]
    fn a_power_cut_ends_only_the_part_that_writes() {
        let run = tempfile::tempdir().unwrap();
        let mut answers = Vec::new();
        for check in ["END Check 1 0", "NOTE it died"] {
            let mut timeline = Timeline::new(run.path()).unwrap();
            timeline.serial("WOB 1 a START Change").unwrap();
            timeline.serial("WOB 2 a SAFE 7").unwrap();
            timeline.host(POWER_CUT).unwrap();
            timeline.new_start();
            assert_eq!(timeline.safe("a"), ["7"]);
            for (index, text) in ["START Check", "PASS 7", check, "DONE"].iter().enumerate() {
                let line = format!("WOB {} a {text}", index + 1);
                timeline.serial(&line).unwrap();
            }
            answers.push(timeline.answer("a"));
            timeline.linux("a", "FAIL 7 is gone").unwrap();
            answers.push(timeline.answer("a"));
        }
        assert_eq!(answers[0], Answer::Passed);
        for failed in &answers[1..] {
            assert!(matches!(failed, Answer::Failed(_)), "{failed:?}");
        }
    }

    #[test]
    fn a_lost_line_is_no_answer() {
        let lost = ["START Change", "PASS one", "END Change 2 0", "DONE"];
        assert!(matches!(answer(&lost), Answer::Unclear(_)));
        let lost = ["START Change", "PASS one", "END Change 1 1", "DONE"];
        assert!(matches!(answer(&lost), Answer::Unclear(_)));

        let run = tempfile::tempdir().unwrap();
        let mut timeline = Timeline::new(run.path()).unwrap();
        for line in [
            "WOB 1 a START Change",
            "\u{1b}[2J\u{1b}[01;01H\u{1b}[=3hdriver: hello",
            "WOB 3 a PASS one",
        ] {
            timeline.serial(line).unwrap();
        }
        assert!(timeline.lost);
        assert_eq!(timeline.moments[1].from, From::Windows);
        assert_eq!(timeline.moments[1].text, "driver: hello");
        assert_eq!(timeline.moments[2].text, "PASS one");
    }
}
