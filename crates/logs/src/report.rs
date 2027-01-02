use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use serde::Serialize;

use crate::{
    answer::{self, moment},
    facts::{self, Fact, Kind},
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
    /// What failed in a start of the answer that went well.
    pub trouble: Trouble,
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
    #[serde(skip)]
    pub trouble: Trouble,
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

/// Windows notes small problems on many healthy computers, such as a service that stopped. The others can cost files or
/// the next start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Trouble {
    None,
    Small,
    Serious,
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
    let newest = starts
        .iter()
        .rev()
        .find_map(|s| s.began)
        .unwrap_or_else(Timestamp::now);
    let entries: Vec<Entry> = (0..starts.len())
        .rev()
        .map(|i| entry(starts, i, newest, zone, private))
        .collect();
    let told = chosen.map_or_else(|| last(starts, &entries), |ago| vec![ago]);
    // The sentences are in the order in which it happened, so the start that matters most is the first.
    let told: Vec<&Entry> = told
        .iter()
        .rev()
        .filter_map(|&ago| entries.get(ago))
        .collect();
    let texts: Vec<_> = told.iter().map(|e| e.answer.as_str()).collect();
    let mut notes: Vec<&str> = Vec::new();
    for note in told.iter().filter_map(|e| e.note.as_deref()) {
        // Two starts can have the same doubt.
        if !notes.iter().any(|n| n.contains(note)) {
            notes.push(note);
        }
    }
    let missing = missing.iter().map(|m| private.clean(m)).collect();
    Report {
        answer: if texts.is_empty() {
            "We found no start of this computer in the logs.".into()
        } else {
            texts.join(" ")
        },
        note: (!notes.is_empty()).then(|| notes.join(" ")),
        sure: !told.is_empty() && told.iter().all(|e| e.sure),
        outcome: told.first().map_or(Outcome::Unknown, |e| e.outcome),
        trouble: told
            .iter()
            .map(|e| e.trouble)
            .max()
            .unwrap_or(Trouble::None),
        time_zone: zone_name(newest, zone),
        about: told.first().map(|e| e.ago),
        missing,
        starts: entries,
    }
}

/// The starts that the answer needs. It is about the last one that tried Windows, and the menu is no such try. After a
/// crash, Windows often runs again when somebody asks, so a good start also needs the one before it.
fn last(starts: &[Start], entries: &[Entry]) -> Vec<usize> {
    let end = |ago: usize| &starts[starts.len() - 1 - ago].end;
    let mut tried = (0..starts.len()).filter(|&ago| entries[ago].outcome != Outcome::Menu);
    let Some(newest) = tried.next() else {
        return (0..starts.len().min(1)).collect();
    };
    let mut told: Vec<usize> = (0..newest.min(1)).chain([newest]).collect();
    if starts[starts.len() - 1 - newest].went_well() {
        let mut before = tried.next();
        // The start in between wrote nothing, and the crash can be from both. That one says so.
        if let (Some(silent), Some(older)) = (before, tried.next())
            && *end(silent) == End::NoTrace
            && matches!(end(older), End::Crashed(_))
        {
            before = Some(older);
        }
        told.extend(before.filter(|&ago| entries[ago].outcome != Outcome::Good));
    }
    told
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

fn zone_name(at: Timestamp, zone: &TimeZone) -> String {
    let minutes = zone.to_offset(at).seconds() / 60;
    let (sign, minutes) = (if minutes < 0 { '-' } else { '+' }, minutes.abs());
    match (minutes / 60, minutes % 60) {
        (0, 0) => "UTC".into(),
        (hours, 0) => format!("UTC{sign}{hours}"),
        (hours, rest) => format!("UTC{sign}{hours}:{rest:02}"),
    }
}

fn entry(
    starts: &[Start],
    i: usize,
    newest: Timestamp,
    zone: &TimeZone,
    private: &Private,
) -> Entry {
    let start = &starts[i];
    let loader = start.loader.as_ref().map(|l| loader_of(l, private));
    let mut answer = answer::about(starts, i, zone, private);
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
    let (mut outcome, mut short) = (
        outcome(&start.end),
        answer::in_short(starts, i, zone, private),
    );
    let mut trouble = Trouble::None;
    if start.went_well() {
        let new = || problems.iter().filter(|p| !p.usual);
        let serious = |p: &Fact| matches!(p.kind, Kind::Btrfs | Kind::Disk | Kind::Hardware);
        let in_loader = loader.as_ref().and_then(loader_trouble);
        trouble = if in_loader.is_some() || new().any(serious) {
            Trouble::Serious
        } else if new().next().is_some() {
            Trouble::Small
        } else {
            Trouble::None
        };
        let new = match new().count() {
            0 => None,
            1 => Some("Windows reported 1 problem".to_owned()),
            new => Some(format!("Windows reported {new} problems")),
        };
        let failed: Vec<_> = in_loader.into_iter().chain(new).collect();
        if !failed.is_empty() {
            answer.text += &format!(" But {}.", failed.join(", and "));
        }
        if !answer.sure {
            outcome = Outcome::Unknown;
            short += ", but another start can be missing";
        }
    }
    let mut time = began(start, zone).map(|at| at.strftime(CLOCK).to_string());
    // Summer time ends or begins between two starts.
    if let (Some(time), Some(at)) = (&mut time, start.began)
        && zone.to_offset(at) != zone.to_offset(newest)
    {
        *time += &format!(" {}", zone_name(at, zone));
    }
    Entry {
        ago: starts.len() - 1 - i,
        began: time,
        outcome,
        answer: answer.text,
        short,
        note: answer.note,
        sure: answer.sure,
        trouble,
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
