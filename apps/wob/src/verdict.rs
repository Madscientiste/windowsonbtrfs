//! Decides what the runs of a test say about a fix. Anything doubtful counts as "not proven".

use serde::Serialize;

/// What a run of a test said, and its log.
pub type Run = (Outcome, String);

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Passed,
    /// A check of the test failed. The text is its first complaint.
    Failed(String),
    /// The test ended without a clear answer, such as on a full disk.
    Unclear(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Proven,
    ProvesNothing,
    FailedSometimes,
    StillFails,
    FailsNow,
    FailsOnNtfs,
    Unclear,
}

/// Trouble of this computer or of the test itself. A test may call it a failure, but the driver did not cause it.
const TROUBLE: &[&str] = &[
    "No space left on device",
    "Cannot allocate memory",
    "Address already in use",
    "QEMU exit 1 ",
    "no finished base VM",
    "socket path over 107",
    "proves nothing",
    "/build.sh first",
    "/build.sh once",
];
/// How a test, or `tools/lab/vm.sh`, says that a check failed.
const FAILURE: &[&str] = &["FAIL", "Windows crashed", "exit-error"];

impl Outcome {
    /// `vm_log` is what `tools/lab/vm.sh` printed, when the test keeps that in a file.
    pub fn read(ok: bool, output: &[String], vm_log: &str) -> Self {
        if ok {
            return Self::Passed;
        }
        let lines = || output.iter().map(String::as_str).chain(vm_log.lines());
        let first =
            |words: &[&str]| lines().find(|line| words.iter().any(|word| line.contains(word)));
        if let Some(line) = first(TROUBLE) {
            return Self::Unclear(clean(line));
        }
        let late = if vm_log.contains("QEMU exit 124") {
            " (the VM ran until its time limit)"
        } else {
            ""
        };
        match first(FAILURE) {
            Some(line) => Self::Failed(clean(line) + late),
            None => {
                let last = output.iter().rfind(|line| !line.trim().is_empty());
                Self::Unclear(clean(last.map_or("it printed nothing", |line| line)) + late)
            }
        }
    }

    /// Without the driver's hash, a result says nothing about a driver.
    pub fn of_unknown_driver(self) -> Self {
        let said = self.reason().unwrap_or("it passed");
        Self::Unclear(format!(
            "Windows never said which driver it had loaded. The test said: {said}"
        ))
    }

    fn reason(&self) -> Option<&str> {
        match self {
            Self::Passed => None,
            Self::Failed(why) | Self::Unclear(why) => Some(why),
        }
    }
}

fn clean(line: &str) -> String {
    let line = line.trim();
    let words = line
        .strip_prefix("error: ")
        .unwrap_or(line)
        .split_whitespace();
    words.collect::<Vec<_>>().join(" ")
}

/// Each run comes with its log. `ntfs` is empty when nobody asked for it.
pub fn judge(before: &[Run], now: &[Run], ntfs: &[Run]) -> Verdict {
    let failed = |runs: &[Run]| {
        let failed = |(outcome, _): &&Run| matches!(outcome, Outcome::Failed(_));
        runs.iter().filter(failed).count()
    };
    let unclear = |(outcome, _): &Run| matches!(outcome, Outcome::Unclear(_));
    let answered = !before.is_empty() && !now.is_empty();
    if !answered || [before, now, ntfs].concat().iter().any(unclear) {
        Verdict::Unclear
    } else if failed(now) > 0 {
        match failed(before) {
            0 => Verdict::FailsNow,
            _ => Verdict::StillFails,
        }
    } else if failed(before) == 0 {
        Verdict::ProvesNothing
    } else if failed(before) < before.len() {
        Verdict::FailedSometimes
    } else if failed(ntfs) > 0 {
        Verdict::FailsOnNtfs
    } else {
        Verdict::Proven
    }
}

impl Verdict {
    pub fn text(self) -> &'static str {
        match self {
            Self::Proven => "proven",
            Self::ProvesNothing => "PROVES NOTHING, it also passes on the old driver",
            Self::FailedSometimes => "NOT PROVEN, the old driver also passed sometimes",
            Self::StillFails => "STILL FAILS",
            Self::FailsNow => "FAILS NOW, and passed on the old driver",
            Self::FailsOnNtfs => "NOT PROVEN, it fails on NTFS too, so look at the test",
            Self::Unclear => "UNCLEAR, a run ended without an answer",
        }
    }
}

/// All the runs of a test on one driver.
#[derive(Serialize)]
pub struct Runs {
    pub runs: usize,
    pub passed: usize,
    /// Why the first run that did not pass stopped.
    pub reason: Option<String>,
    /// The log of that run, or of the first one.
    pub log: String,
}

impl Runs {
    pub fn sum(runs: &[Run]) -> Self {
        let bad = runs.iter().find(|(outcome, _)| *outcome != Outcome::Passed);
        Self {
            runs: runs.len(),
            passed: runs.iter().filter(|run| run.0 == Outcome::Passed).count(),
            reason: bad.and_then(|run| run.0.reason()).map(Into::into),
            log: bad
                .or(runs.first())
                .map_or(String::new(), |run| run.1.clone()),
        }
    }

    pub fn text(&self) -> String {
        let count = match (self.runs, self.passed) {
            (1, _) => String::new(),
            (runs, passed) if passed == runs => format!(" {runs} of {runs}"),
            (runs, passed) => format!("failed {} of {runs}: ", runs - passed),
        };
        match &self.reason {
            None => format!("passed{count}"),
            Some(reason) => format!("{count}\"{reason}\""),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(output: &str, vm_log: &str) -> Outcome {
        let lines: Vec<_> = output.lines().map(Into::into).collect();
        Outcome::read(false, &lines, vm_log)
    }

    /// One run for each letter: passed, failed or unclear.
    fn runs(letters: &str) -> Vec<Run> {
        let outcome = |letter| match letter {
            'p' => Outcome::Passed,
            'f' => Outcome::Failed("x".into()),
            _ => Outcome::Unclear("x".into()),
        };
        let log = |index| format!("{index}.log");
        let letters = letters.chars().enumerate();
        letters
            .map(|(index, letter)| (outcome(letter), log(index)))
            .collect()
    }

    #[test]
    fn the_first_complaint_is_the_reason() {
        let output = "T PASS  one\nT FAIL  two   is wrong\nerror: FAIL: 1 checks failed";
        assert_eq!(
            read(output, ""),
            Outcome::Failed("T FAIL two is wrong".into())
        );
        let crash = read(
            "error: FAIL: see vm.log",
            "error: Windows crashed; what the job wrote is in out",
        );
        assert_eq!(crash, Outcome::Failed("FAIL: see vm.log".into()));
    }

    #[test]
    fn trouble_of_the_computer_is_no_failure_of_the_driver() {
        let full = read(
            "error: FAIL: Windows is frozen",
            "qemu: No space left on device",
        );
        assert_eq!(
            full,
            Outcome::Unclear("qemu: No space left on device".into())
        );
        assert!(matches!(
            read("error: this run proves nothing", ""),
            Outcome::Unclear(_)
        ));
        assert!(matches!(
            read("error: the VM did not stop", ""),
            Outcome::Unclear(_)
        ));
        assert!(matches!(read("", ""), Outcome::Unclear(_)));
    }

    #[test]
    fn a_time_limit_is_told() {
        let frozen = read(
            "error: FAIL: Windows is frozen",
            "error: QEMU exit 124 (124 means",
        );
        assert_eq!(
            frozen,
            Outcome::Failed("FAIL: Windows is frozen (the VM ran until its time limit)".into())
        );
    }

    #[test]
    fn only_a_change_from_failed_to_passed_is_a_proof() {
        for (before, now, ntfs, verdict) in [
            ("f", "p", "", Verdict::Proven),
            ("ff", "pp", "pp", Verdict::Proven),
            ("p", "p", "p", Verdict::ProvesNothing),
            ("fp", "pp", "", Verdict::FailedSometimes),
            ("f", "f", "p", Verdict::StillFails),
            ("ff", "pf", "", Verdict::StillFails),
            ("p", "f", "p", Verdict::FailsNow),
            ("f", "p", "f", Verdict::FailsOnNtfs),
            ("u", "p", "", Verdict::Unclear),
            ("f", "u", "", Verdict::Unclear),
            ("f", "p", "u", Verdict::Unclear),
            ("", "p", "", Verdict::Unclear),
        ] {
            let judged = judge(&runs(before), &runs(now), &runs(ntfs));
            assert_eq!(judged, verdict, "{before} {now} {ntfs}");
        }
    }

    #[test]
    fn runs_are_told_in_a_few_words() {
        let mixed = Runs::sum(&runs("pf"));
        assert_eq!(mixed.text(), "failed 1 of 2: \"x\"");
        assert_eq!(mixed.log, "1.log");
        assert_eq!(Runs::sum(&runs("p")).text(), "passed");
    }
}
