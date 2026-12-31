//! How a snapshot is named. Pure code, tested on Linux.

use std::fmt;

/// The top of the disk. The first Windows lives there, and so does the folder with the snapshots.
pub const TOP: u64 = 5;

/// A local time as the names of our snapshots write it: "2026-12-30 18.30". The boot menu reads it too.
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

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
