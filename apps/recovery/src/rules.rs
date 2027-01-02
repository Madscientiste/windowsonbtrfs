//! What a snapshot is, and which ones may go. Pure code, tested on Linux.

use std::{collections::HashSet, fmt, path::PathBuf};

use serde::{Serialize, Serializer};

/// The top of the disk. The first Windows lives there, and so does the folder with the snapshots.
pub const TOP: u64 = 5;

/// A local time as the names of our snapshots write it: "2026-12-30 18.30". The boot menu reads it too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
}

impl fmt::Display for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self {
            year,
            month,
            day,
            hour,
            minute,
        } = self;
        write!(f, "{year:04}-{month:02}-{day:02} {hour:02}.{minute:02}")
    }
}

impl Serialize for Stamp {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

/// Splits the name of one of our snapshots into its time and its label.
pub fn parse_name(name: &str) -> Option<(Stamp, &str)> {
    let (time, rest) = name.split_at_checked(16)?;
    let label = if rest.is_empty() {
        rest
    } else {
        rest.strip_prefix(' ')?
    };
    let number = |from: usize, to: usize| time.get(from..to)?.parse().ok();
    let stamp = Stamp {
        year: number(0, 4)?,
        month: number(5, 7)?,
        day: number(8, 10)?,
        hour: number(11, 13)?,
        minute: number(14, 16)?,
    };
    // Written back, it has to be the same: this finds "2026/12-30" and "+026-12-30".
    let real = (1..=12).contains(&stamp.month) && (1..=31).contains(&stamp.day);
    (real && stamp.to_string() == time).then_some((stamp, label))
}

/// The label as it goes into the name of a folder.
pub fn check_label(label: &str) -> Result<&str, String> {
    let label = label.trim().trim_end_matches('.');
    if let Some(bad) = label
        .chars()
        .find(|c| c.is_control() || r#"\/:*?"<>|"#.contains(*c))
    {
        return Err(format!(
            "a label can't contain {bad:?}, because it becomes the name of a folder"
        ));
    }
    if label.chars().count() > 80 {
        return Err("the label is too long: use at most 80 characters".into());
    }
    Ok(label)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The first Windows of the disk.
    First,
    /// The driver makes one when a snapshot starts, so that the snapshot itself never changes.
    Copy,
    Daily,
    ByHand,
    /// Its deletion stopped halfway.
    HalfDeleted,
}

#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub id: u64,
    pub name: String,
    pub kind: Kind,
    pub taken: Option<Stamp>,
    pub label: String,
    pub running: bool,
    pub read_only: bool,
    /// It has the owner of `C:\`, or an administrator made it.
    pub ours: bool,
    /// Why it can't be deleted, or nothing when it can.
    pub locked: Option<&'static str>,
    /// Why the daily run leaves this daily one alone. Nothing: it goes in one of the next nights.
    pub kept_for: Option<KeptFor>,
    #[serde(skip)]
    pub path: PathBuf,
}

/// What Windows says about a folder that holds a snapshot.
pub struct Found {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub read_only: bool,
    pub in_daily: bool,
    pub ours: bool,
    pub half_deleted: bool,
}

impl Snapshot {
    pub fn new(found: Found, running: u64) -> Self {
        let Found {
            id,
            name,
            path,
            read_only,
            in_daily,
            ours,
            half_deleted,
        } = found;
        let (taken, label) = match parse_name(&name) {
            Some((stamp, label)) => (Some(stamp), label.to_owned()),
            None => (None, name.clone()),
        };
        let kind = if id == TOP {
            Kind::First
        } else if half_deleted {
            Kind::HalfDeleted
        } else if !read_only {
            Kind::Copy
        } else if in_daily && taken.is_some() && label.is_empty() {
            Kind::Daily
        } else {
            Kind::ByHand
        };
        Self {
            id,
            name,
            kind,
            taken,
            label,
            running: id == running,
            read_only,
            ours,
            locked: None,
            kept_for: None,
            path,
        }
    }
}

/// The list finds a snapshot inside the running copy twice: below the top of the disk, and below `C:`.
pub fn once(mut found: Vec<Found>) -> Vec<Found> {
    let mut seen = HashSet::new();
    found.retain(|f| seen.insert(f.id));
    found
}

/// Fills in which ones can't be deleted. `runs_normal`: the Windows that runs now is the one that starts by default.
/// The driver can't say which one that is. But a snapshot never is: only a Windows that ran can become it.
pub fn lock(all: &mut [Snapshot], runs_normal: bool) {
    let paths: Vec<_> = all.iter().map(|s| s.path.clone()).collect();
    for s in all {
        s.locked = if s.running {
            Some("It is the Windows that runs now.")
        } else if s.id == TOP {
            Some("The snapshots are inside this Windows, so it has to stay.")
        } else if paths.iter().any(|p| *p != s.path && p.starts_with(&s.path)) {
            Some("Other snapshots are inside it. Delete those first.")
        } else if !s.read_only && s.kind != Kind::HalfDeleted && !runs_normal {
            Some(
                "It may be the Windows that starts by default. Keep the one that runs now first, or restart without a snapshot.",
            )
        } else {
            None
        };
    }
}

/// The newest first. The Windows without a date come before them, and the one that runs now is on top.
pub fn sort(all: &mut [Snapshot]) {
    all.sort_by_key(|s| std::cmp::Reverse((s.running, s.taken.is_none(), s.taken, s.id)));
}

/// The driver needs room to write, also for a deletion. With less, the daily run only finishes what is half deleted.
pub const ROOM: u64 = 10_000_000_000;

#[derive(Debug, PartialEq, Eq)]
pub enum Daily {
    Take,
    /// A snapshot was started, and not kept.
    NotNormal,
    /// There is one of today already.
    Done,
    DiskFull,
}

/// The settings are inside each Windows. So a snapshot that starts has those of its own day, and must not follow them.
pub fn daily(all: &[Snapshot], runs_normal: bool, now: Stamp, free: u64) -> Daily {
    let today = |t: Stamp| (t.year, t.month, t.day) == (now.year, now.month, now.day);
    if !runs_normal {
        Daily::NotNormal
    } else if free < ROOM {
        Daily::DiskFull
    } else if all
        .iter()
        .any(|s| s.kind == Kind::Daily && s.taken.is_some_and(today))
    {
        Daily::Done
    } else {
        Daily::Take
    }
}

/// This program took it, and nobody made it writable. One that Linux made has no such name.
pub fn is_our_own(s: &Snapshot) -> bool {
    matches!(s.kind, Kind::Daily | Kind::ByHand) && s.ours && s.taken.is_some() && !s.running
}

/// How many of the newest ones stay, and of how many weeks and months before those the newest one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Keep {
    #[serde(rename = "keep")]
    pub daily: u32,
    pub weekly: u32,
    pub monthly: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeptFor {
    Day,
    Week,
    Month,
}

/// Each Monday, this number is one higher.
fn week(t: Stamp) -> u32 {
    let (year, month, day) = (u32::from(t.year), u32::from(t.month), u32::from(t.day));
    // March is the first month here, so that a leap day is the last of its year.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year.saturating_sub(1), month + 9)
    };
    (y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day + 1) / 7
}

fn month(t: Stamp) -> u32 {
    u32::from(t.year) * 12 + u32::from(t.month)
}

/// Which daily ones stay, and for what. First the newest ones. Then, of each week before those, the newest. Then the same
/// for each month before those weeks. A week that has a newer one that stays needs no second one: that one would go as
/// soon as the newer one is the newest of its week. A week without a snapshot costs nothing. The numbers tell the order:
/// the clock can be wrong.
pub fn stay(all: &[Snapshot], keep: Keep) -> Vec<(u64, KeptFor)> {
    let mut daily: Vec<_> = all.iter().filter(|s| s.kind == Kind::Daily).collect();
    daily.sort_by_key(|s| std::cmp::Reverse(s.id));
    let (newest, mut older) = daily.split_at(daily.len().min(keep.daily.max(1) as usize));
    let mut stay: Vec<_> = newest.iter().map(|s| (*s, KeptFor::Day)).collect();
    let weeks = (keep.weekly, KeptFor::Week, week as fn(Stamp) -> u32);
    let months = (keep.monthly, KeptFor::Month, month as fn(Stamp) -> u32);
    for (count, what, number) in [weeks, months] {
        let mut seen: Vec<_> = stay.iter().map(|(s, _)| s.taken.map(number)).collect();
        let newer = seen.len();
        while let [next, rest @ ..] = older {
            let at = next.taken.map(number);
            if !seen.contains(&at) {
                if seen.len() - newer == count as usize {
                    break;
                }
                seen.push(at);
                stay.push((*next, what));
            }
            older = rest;
        }
    }
    stay.into_iter().map(|(s, what)| (s.id, what)).collect()
}

/// A number that is wrong or old must never cost many snapshots in one night.
pub const AT_ONCE: usize = 2;

/// The oldest of the daily ones that don't stay, and all that an earlier run left half deleted.
pub fn too_old(all: &[Snapshot], keep: Keep) -> Vec<&Snapshot> {
    let stay = stay(all, keep);
    let goes = |s: &&Snapshot| s.kind == Kind::Daily && stay.iter().all(|(id, _)| *id != s.id);
    let mut old: Vec<_> = all.iter().filter(goes).collect();
    old.sort_by_key(|s| s.id);
    let half = all.iter().filter(|s| s.kind == Kind::HalfDeleted);
    let free = |s: &&Snapshot| s.locked.is_none();
    half.filter(free)
        .chain(old.into_iter().filter(free).take(AT_ONCE))
        .collect()
}

/// Whether a scheduled task, as Windows writes it, runs our daily command in this program with all rights. Only an
/// administrator can make one that does.
pub fn is_our_task(task: &str, program: &str) -> bool {
    let task = task.to_lowercase();
    let part = |name: &str| {
        let (_, rest) = task.split_once(&format!("<{name}>"))?;
        let (part, rest) = rest.split_once(&format!("</{name}>"))?;
        (!rest.contains(&format!("<{name}>"))).then(|| part.trim())
    };
    // These can hide a part that Windows does not use.
    let hidden = task.contains("<!") || task.contains("<data");
    let program = program.replace('&', "&amp;").to_lowercase();
    !hidden
        && !task.contains("<enabled>false")
        && part("principals").is_some_and(|p| p.contains("<userid>s-1-5-18</userid>"))
        && part("command") == Some(&program)
        && part("arguments") == Some("daily")
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
