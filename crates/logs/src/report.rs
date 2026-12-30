use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use serde::Serialize;

use crate::{
    answer::{self, Answer, moment},
    facts::{self, Fact},
    privacy::Private,
    starts::{End, Start},
};

/// How the report writes a moment.
const CLOCK: &str = "%Y-%m-%d %H:%M:%S";

/// All that the screens and `--json` may show. Every text in it is clean of personal details.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub answer: String,
    pub note: Option<String>,
    pub sure: bool,
    pub outcome: Outcome,
    /// How far all times here are from UTC, such as "UTC+1".
    pub time_zone: String,
    /// The start that the answer is about: how many starts ago it was.
    pub about: Option<usize>,
    /// What we could not read.
    pub missing: Vec<String>,
    /// The newest first.
    pub starts: Vec<Entry>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    /// How many starts ago. 0 is the last one.
    pub ago: usize,
    pub began: Option<String>,
    pub outcome: Outcome,
    pub answer: String,
    /// The answer in a few words.
    pub short: String,
    pub note: Option<String>,
    pub sure: bool,
    pub loader: Option<Loader>,
    /// Windows went on from hibernation.
    pub woke: bool,
    /// The four numbers that Windows gives with a crash.
    pub crash_parameters: Vec<String>,
    pub problems: Vec<Fact>,
    pub changes: Vec<Fact>,
    /// The start that `changes` counts from.
    pub changes_since: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Good,
    Crashed,
    Stopped,
    Menu,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub struct Loader {
    pub number: u32,
    pub version: Option<String>,
    pub secure_boot: Option<String>,
    pub choice: Option<String>,
    pub options: Option<String>,
    pub started_by: Option<String>,
    /// Steps that failed, although the loader may have gone on.
    pub errors: Vec<String>,
    pub steps: Vec<LoaderStep>,
    pub last_line_cut: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct LoaderStep {
    pub seconds: f64,
    pub text: String,
}

/// `chosen` is how many starts ago, or nothing for the answer about the last one.
pub fn report(
    starts: &[Start],
    missing: Vec<String>,
    chosen: Option<usize>,
    zone: &TimeZone,
    private: &Private,
) -> Report {
    let entries: Vec<Entry> = (0..starts.len())
        .rev()
        .map(|i| entry(starts, i, zone, private))
        .collect();
    let (answer, about, outcome) = match (chosen, entries.as_slice()) {
        (_, []) => {
            let text = "We found no start of this computer in the logs.".into();
            (
                Answer {
                    text,
                    note: None,
                    sure: false,
                },
                None,
                Outcome::Unknown,
            )
        }
        (Some(ago), _) => {
            let entry = &entries[ago.min(entries.len() - 1)];
            (entry.answer(), Some(ago), entry.outcome)
        }
        (None, _) => last(starts, &entries),
    };
    let missing = missing.iter().map(|m| private.clean(m)).collect();
    Report {
        answer: answer.text,
        note: answer.note,
        sure: answer.sure,
        outcome,
        time_zone: time_zone(starts, zone),
        about,
        missing,
        starts: entries,
    }
}

/// Why a start that stopped in our loader can be missing from the list, and how to see it.
const NO_LOADER_LOG: &str = if cfg!(windows) {
    "Try again as administrator, or name the log of our boot loader with --boot-log FILE."
} else {
    "Mount the boot partition, or name the log with --boot-log FILE. It is EFI/WindowsOnBtrfs/boot.log there."
};

/// The answer is about the last start that tried Windows. After a crash, Windows often runs again when somebody asks,
/// so it can also be about the start before that one.
fn last(starts: &[Start], entries: &[Entry]) -> (Answer, Option<usize>, Outcome) {
    let tried = |from: usize| (from..entries.len()).find(|&i| entries[i].outcome != Outcome::Menu);
    let newest = tried(0).unwrap_or(0);
    let entry = &entries[newest];
    let mut answer = entry.answer();
    let menu = if newest > 0 {
        "The last start ended in the boot menu. "
    } else {
        ""
    };
    if entry.outcome != Outcome::Good {
        answer.text = format!("{menu}{}", answer.text);
        return (answer, Some(newest), entry.outcome);
    }
    let name = if newest > 0 {
        "The one before"
    } else {
        "The last start"
    };
    let gap = can_hide_a_start(&starts[..starts.len() - newest]);
    let mut before = tried(newest + 1);
    if let Some(older) = before.and_then(|b| tried(b + 1))
        && before.is_some_and(|b| starts[starts.len() - 1 - b].end == End::NoTrace)
        && matches!(&starts[starts.len() - 1 - older].end, End::Crashed(crash) if crash.shared)
    {
        before = Some(older);
    }
    if let Some(b) = before
        && matches!(entries[b].outcome, Outcome::Crashed | Outcome::Stopped)
    {
        let mut bad = entries[b].answer();
        let one = if b == 1 && !gap {
            "the one before"
        } else {
            "an earlier one"
        };
        bad.text = format!("{menu}{name} went well, but {one} did not. {}", bad.text);
        return (bad, Some(b), entries[b].outcome);
    }
    let new = entry.problems.iter().filter(|p| !p.usual).count();
    let problems = match new {
        0 => None,
        1 => Some("Windows reported 1 problem".to_owned()),
        _ => Some(format!("Windows reported {new} problems")),
    };
    let trouble = entry.loader.as_ref().and_then(loader_trouble);
    let bad: Vec<_> = trouble.into_iter().chain(problems).collect();
    if gap {
        let bad = bad.join(", and ");
        let seen = if bad.is_empty() {
            "Nothing went wrong".into()
        } else {
            bad
        };
        let text = format!(
            "{menu}{seen} in the last start that we can see. But the log of our boot loader is missing or has a gap, \
             so another start can have stopped there."
        );
        let note = entry.loader.is_none().then(|| NO_LOADER_LOG.to_owned());
        let answer = Answer {
            text,
            note,
            sure: false,
        };
        return (answer, Some(newest), Outcome::Unknown);
    }
    answer.text = match (bad.is_empty(), newest) {
        (true, 0) => "Nothing went wrong in the last start.".into(),
        (true, _) => format!("{menu}Nothing went wrong in the one before."),
        _ => format!("{menu}{name} went well, but {}.", bad.join(", and ")),
    };
    (answer, Some(newest), Outcome::Good)
}

/// A start that stopped in our loader is only in the loader's own log, which counts all starts.
fn can_hide_a_start(starts: &[Start]) -> bool {
    let mut numbers = starts.iter().rev().map(|s| Some(s.loader.as_ref()?.number));
    let Some(newest) = numbers.next().flatten() else {
        return true;
    };
    newest > 1 && numbers.flatten().next() != Some(newest - 1)
}

/// What failed in our loader although Windows started in the end.
fn loader_trouble(loader: &Loader) -> Option<String> {
    let error = loader
        .errors
        .iter()
        .find(|e| e.starts_with("start_with_microsoft"));
    let went_on = |s: &LoaderStep| s.text == "going on without Microsoft's loader";
    if error.is_some() || loader.steps.iter().any(went_on) {
        let why = error.map(|e| format!(" ({e})")).unwrap_or_default();
        return Some(format!(
            "Microsoft's loader failed, so ours started Windows{why}"
        ));
    }
    let error = loader.errors.first()?;
    Some(format!("a step of our boot loader failed ({error})"))
}

fn time_zone(starts: &[Start], zone: &TimeZone) -> String {
    let newest = starts.iter().rev().find_map(|s| s.began);
    let minutes = zone
        .to_offset(newest.unwrap_or_else(Timestamp::now))
        .seconds()
        / 60;
    let (sign, minutes) = (if minutes < 0 { '-' } else { '+' }, minutes.abs());
    match (minutes / 60, minutes % 60) {
        (0, 0) => "UTC".into(),
        (hours, 0) => format!("UTC{sign}{hours}"),
        (hours, rest) => format!("UTC{sign}{hours}:{rest:02}"),
    }
}

impl Entry {
    fn answer(&self) -> Answer {
        Answer {
            text: self.answer.clone(),
            note: self.note.clone(),
            sure: self.sure,
        }
    }
}

fn entry(starts: &[Start], i: usize, zone: &TimeZone, private: &Private) -> Entry {
    let (start, ago) = (&starts[i], starts.len() - 1 - i);
    let name = match ago {
        0 => "The last start".to_owned(),
        _ => began(start, zone).map_or_else(
            || "This start".into(),
            |at| format!("The start {}", moment(at)),
        ),
    };
    let loader = start.loader.as_ref().map(|l| loader_of(l, private));
    let answer = answer::about(start, &name, zone, private);
    let good = (0..i)
        .rev()
        .find(|&g| starts[g].went_well() && starts[g].windows.is_some());
    let events = |i: usize| starts[i].windows.iter().flat_map(|w| &w.events);
    let mut problems = start
        .windows
        .as_ref()
        .map(|w| facts::problems(&w.events, private))
        .unwrap_or_default();
    // A Windows that wakes up does not load its drivers again, so it can't show what is usual.
    let mut before = starts[..i].iter().rev().filter(|s| s.went_well());
    if let Some(good) = before.find_map(|s| s.windows.as_ref().filter(|w| !w.woke)) {
        let usual = facts::problems(&good.events, private);
        problems
            .iter_mut()
            .for_each(|p| p.usual = usual.iter().any(|u| u.text == p.text));
    }
    Entry {
        ago,
        began: began(start, zone).map(|at| at.strftime(CLOCK).to_string()),
        outcome: outcome(&start.end),
        answer: match loader.as_ref().and_then(loader_trouble) {
            Some(trouble) if start.went_well() => format!("{} But {trouble}.", answer.text),
            _ => answer.text,
        },
        short: answer::in_short(start, zone, private),
        note: answer.note,
        sure: answer.sure,
        loader,
        woke: start.windows.as_ref().is_some_and(|w| w.woke),
        crash_parameters: match &start.end {
            End::Crashed(crash) => crash.parameters.iter().map(|p| private.clean(p)).collect(),
            _ => vec![],
        },
        problems: timed(problems, zone),
        // An update of the good start itself only counts at the next start.
        changes: timed(
            facts::changes((good.unwrap_or(i)..=i).flat_map(events), private),
            zone,
        ),
        changes_since: good.and_then(|g| began(&starts[g], zone)).map(moment),
    }
}

fn timed(mut facts: Vec<Fact>, zone: &TimeZone) -> Vec<Fact> {
    for fact in &mut facts {
        fact.time = Some(zone.to_datetime(fact.at).strftime(CLOCK).to_string());
    }
    facts
}

/// Without a time zone, this is what the clock of the computer showed.
pub(crate) fn began(start: &Start, zone: &TimeZone) -> Option<DateTime> {
    let known = start.began.map(|at| zone.to_datetime(at));
    known.or_else(|| start.loader.as_ref()?.time)
}

fn outcome(end: &End) -> Outcome {
    use crate::boot_log::LoaderEnd;
    match end {
        End::Running | End::Clean | End::Hibernated => Outcome::Good,
        End::Crashed(_) => Outcome::Crashed,
        End::InLoader(LoaderEnd::Menu) => Outcome::Menu,
        End::Cut { .. } | End::Open | End::NoTrace | End::InLoader(_) => Outcome::Stopped,
        End::InSnapshot | End::Elsewhere | End::DidNotWake | End::Damaged | End::Unknown => {
            Outcome::Unknown
        }
    }
}

fn loader_of(start: &crate::boot_log::LoaderStart, private: &Private) -> Loader {
    let clean = |text: &Option<String>| text.as_ref().map(|t| private.clean(t));
    Loader {
        number: start.number,
        version: clean(&start.loader),
        secure_boot: clean(&start.secure_boot),
        choice: clean(&start.choice),
        options: clean(&start.options),
        started_by: clean(&start.started_by),
        errors: start.errors.iter().map(|e| private.clean(e)).collect(),
        steps: (start.steps.iter())
            .map(|s| LoaderStep {
                seconds: f64::from(s.at) / 100.0,
                text: private.clean(&s.text),
            })
            .collect(),
        last_line_cut: start.cut,
    }
}
