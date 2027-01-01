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
    "QEMU exit ",
    " Killed ",
    "terminating on signal ",
    "the lab itself failed",
    "QEMU did not show ",
    "Failed to get \"",
    "no finished base VM",
    "socket path over 107",
    "proves nothing",
    "the cut itself failed",
    "the check itself stopped",
    "/build.sh first",
    "/build.sh once",
];

/// The first line that says why a run has no result.
pub fn trouble(output: &[String], files: &[String]) -> Option<String> {
    let lines = output.iter().map(String::as_str);
    let mut all = lines.chain(files.iter().flat_map(|file| file.lines()));
    all.find(|line| TROUBLE.iter().any(|word| line.contains(word)))
        .map(clean)
}

impl Outcome {
    /// `vm_log` is what `tools/lab/vm.sh` printed. `files` has all the text that the run left, that one too.
    pub fn read(ok: bool, output: &[String], vm_log: &str, files: &[String]) -> Self {
        if ok {
            return Self::Passed;
        }
        if let Some(why) = trouble(output, files) {
            return Self::Unclear(why);
        }
        let printed = || output.iter().map(String::as_str);
        let mut told = printed().chain(vm_log.lines());
        if let Some(line) = told.find(|line| is_failure_line(line)) {
            return Self::Failed(clean(line));
        }
        let last = printed().rfind(|line| !line.trim().is_empty());
        Self::Unclear(clean(last.unwrap_or("it printed nothing")))
    }

    /// Without the driver's hash, a result says nothing about a driver.
    pub fn of_unknown_driver(self) -> Self {
        if let Self::Unclear(_) = self {
            return self;
        }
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

/// Whether a line announces a real failure, ignoring lines like "T PASS  0 FAIL so far".
pub(crate) fn is_failure_line(line: &str) -> bool {
    if line.contains("Windows crashed") || line.contains("exit-error") {
        return true;
    }
    let trimmed = line.trim_start();
    if trimmed.starts_with("PASS") || trimmed.starts_with("T PASS") {
        return false;
    }
    let Some(pos) = trimmed.find("FAIL") else {
        return false;
    };
    trimmed[..pos].split_whitespace().last() != Some("0")
}

pub(crate) fn clean(line: &str) -> String {
    let words: Vec<_> = line.split_whitespace().collect();
    let line = words.join(" ");
    line.strip_prefix("error: ").unwrap_or(&line).to_owned()
}

/// Each run comes with its log. `ntfs` is empty when nobody asked for it.
pub fn judge(before: &[Run], now: &[Run], ntfs: &[Run]) -> Verdict {
    let bad = |run: &&Run| matches!(run.0, Outcome::Failed(_));
    let failed = |runs: &[Run]| runs.iter().filter(bad).count();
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

/// What `wob prove` tells about one test.
#[derive(Serialize)]
pub struct Report {
    pub test: String,
    pub verdict: Verdict,
    pub before: Runs,
    pub now: Runs,
    pub ntfs: Option<Runs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rerun: Option<String>,
}

impl Report {
    /// `sides` has the runs on the old driver, on the new one, and on NTFS when somebody asked for it.
    pub fn new(test: &str, sides: &[Vec<Run>]) -> Self {
        let runs = |side: usize| sides.get(side).map_or(&[][..], Vec::as_slice);
        Self {
            test: test.into(),
            verdict: judge(runs(0), runs(1), runs(2)),
            before: Runs::sum(runs(0)),
            now: Runs::sum(runs(1)),
            ntfs: sides.get(2).map(|runs| Runs::sum(runs)),
            rerun: None,
        }
    }

    /// One line for the test, and one for each log that is worth reading.
    pub fn lines(&self) -> Vec<String> {
        let mut sides = vec![("before", &self.before), ("now", &self.now)];
        sides.extend(self.ntfs.iter().map(|runs| ("on NTFS", runs)));
        let told: Vec<_> = sides
            .iter()
            .map(|(name, runs)| format!("{name}: {}", runs.text()))
            .collect();
        let (test, verdict) = (&self.test, self.verdict.text());
        let mut lines = vec![format!("{test}: {verdict}. {}", told.join(", "))];
        if self.verdict != Verdict::Proven {
            let logs = sides.iter();
            lines.extend(logs.map(|(name, runs)| format!("  log {name}: {}", runs.log)));
            if let Some(cmd) = &self.rerun {
                lines.push(format!("  again: {cmd}"));
            }
        }
        lines
    }
}

/// All the runs of a test on one driver.
#[derive(Serialize)]
pub struct Runs {
    pub runs: usize,
    pub passed: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub unclear: usize,
    /// Why the first run that did not pass stopped.
    pub reason: Option<String>,
    /// The log of that run, or of the first one.
    pub log: String,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl Runs {
    pub fn sum(runs: &[Run]) -> Self {
        let bad = runs
            .iter()
            .find(|(outcome, _)| matches!(outcome, Outcome::Unclear(_)))
            .or_else(|| runs.iter().find(|(outcome, _)| *outcome != Outcome::Passed));
        Self {
            runs: runs.len(),
            passed: runs.iter().filter(|run| run.0 == Outcome::Passed).count(),
            unclear: runs
                .iter()
                .filter(|run| matches!(run.0, Outcome::Unclear(_)))
                .count(),
            reason: bad.and_then(|run| run.0.reason()).map(Into::into),
            log: bad
                .or(runs.first())
                .map_or(String::new(), |run| run.1.clone()),
        }
    }

    pub fn text(&self) -> String {
        let count = match (self.runs, self.passed, self.unclear) {
            (1, _, _) => String::new(),
            (runs, passed, 0) if passed == runs => format!(" {runs} of {runs}"),
            (runs, passed, 0) => format!("failed {} of {runs}: ", runs - passed),
            (runs, _, u) => format!("unclear {u} of {runs}: "),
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
        Outcome::read(false, &lines, vm_log, &[vm_log.into()])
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
        for (output, vm_log) in [
            ("error: FAIL: frozen", "qemu: No space left on device"),
            ("error: FAIL: frozen", "error: QEMU exit 124 (124 means"),
            ("error: FAIL: frozen", "error: QEMU exit 137 (124 means"),
            ("error: this run proves nothing", ""),
            ("cut-1: the cut itself failed\nerror: FAIL: 1 of 12", ""),
            ("error: the VM did not stop", ""),
            ("", ""),
        ] {
            let told = read(output, vm_log);
            assert!(
                matches!(told, Outcome::Unclear(_)),
                "{output} {vm_log}: {told:?}"
            );
        }
    }

    #[test]
    fn a_result_of_an_unknown_driver_is_no_answer() {
        let told = Outcome::Passed.of_unknown_driver();
        assert!(matches!(told, Outcome::Unclear(_)), "{told:?}");
        let full = Outcome::Unclear("full disk".into());
        assert_eq!(full.clone().of_unknown_driver(), full);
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

        let unclear = Runs::sum(&[
            (Outcome::Failed("driver bug".into()), "0.log".into()),
            (Outcome::Unclear("QEMU exit 137".into()), "1.log".into()),
        ]);
        assert_eq!(unclear.reason.as_deref(), Some("QEMU exit 137"));
        assert_eq!(unclear.log, "1.log");
        assert_eq!(unclear.text(), "unclear 1 of 2: \"QEMU exit 137\"");
    }
}
