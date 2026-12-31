//! What a snapshot is. Pure code, tested on Linux.

use std::{collections::HashSet, fmt};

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
}

/// What Windows says about a folder that holds a snapshot.
pub struct Found {
    pub id: u64,
    pub name: String,
    pub read_only: bool,
    pub in_daily: bool,
}

impl Snapshot {
    pub fn new(found: Found, running: u64) -> Self {
        let Found {
            id,
            name,
            read_only,
            in_daily,
        } = found;
        let (taken, label) = match parse_name(&name) {
            Some((stamp, label)) => (Some(stamp), label.to_owned()),
            None => (None, name.clone()),
        };
        let kind = if id == TOP {
            Kind::First
        } else if !read_only {
            Kind::Copy
        } else if in_daily && taken.is_some() {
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
        }
    }
}

/// The list finds a snapshot inside the running copy twice: below the top of the disk, and below `C:`.
pub fn once(mut found: Vec<Found>) -> Vec<Found> {
    let mut seen = HashSet::new();
    found.retain(|f| seen.insert(f.id));
    found
}

/// The newest first. The Windows without a date come before them, and the one that runs now is on top.
pub fn sort(all: &mut [Snapshot]) {
    all.sort_by_key(|s| std::cmp::Reverse((s.running, s.taken.is_none(), s.taken, s.id)));
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
