//! Refuses a run on a computer that is almost full: a full disk pauses every VM on it.

use std::{env, fs, process::Command, time::SystemTime};

use anyhow::{Context, Result, bail};

use crate::{host, project::Project};

/// Room for 4 VMs that each write a few GB.
const FREE_GB: u64 = 25;

pub fn check(project: &Project) -> Result<()> {
    let least = match env::var("WOB_FREE_GB") {
        Ok(number) => number.parse().context("WOB_FREE_GB must be a number")?,
        Err(_) => FREE_GB,
    };
    if let Some(free) = host::free_gb(&project.lab)
        && free < least
    {
        bail!(
            "only {free} GB of the disk is free, and a run needs {least} GB: remove old files first"
        );
    }
    let Some((most, more)) = limit(project)? else {
        return Ok(());
    };
    let used = used_mb(project, more.iter().map(String::as_str))?;
    let _ = fs::write(project.lab.join("disk-used"), format!("{used}\n"));
    if used > most * 1024 {
        bail!(
            "the lab and its folders hold {} GB, over the limit of {most} GB: remove old files first",
            used / 1024
        );
    }
    Ok(())
}

/// Reads `.lab/disk-limit`, such as "120 /home/me/scratch".
pub fn limit(project: &Project) -> Result<Option<(u64, Vec<String>)>> {
    let Ok(text) = fs::read_to_string(project.lab.join("disk-limit")) else {
        return Ok(None);
    };
    let mut words = text.split_whitespace();
    let most = words.next().and_then(|number| number.parse().ok());
    let most: u64 = most.context(".lab/disk-limit must start with a number of GB")?;
    Ok(Some((most, words.map(str::to_owned).collect())))
}

/// Returns the last measured total in MB and its age in seconds, without running `du`.
pub fn cached_used(project: &Project) -> Option<(u64, u64)> {
    let path = project.lab.join("disk-used");
    let mb: u64 = fs::read_to_string(&path).ok()?.trim().parse().ok()?;
    let modified = fs::metadata(&path).ok()?.modified().ok()?;
    let age = SystemTime::now().duration_since(modified).ok()?.as_secs();
    Some((mb, age))
}

fn used_mb<'a>(project: &Project, more: impl Iterator<Item = &'a str>) -> Result<u64> {
    let git = Command::new("git")
        .current_dir(&project.root)
        .args(["worktree", "list", "--porcelain"])
        .output()?;
    let worktrees = String::from_utf8_lossy(&git.stdout);
    let worktrees = worktrees
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "));
    // It counts a folder inside another one only once, and leaves out what this user can't read.
    let du = Command::new("du")
        .args(["-sc", "--block-size=1M"])
        .arg(&project.lab)
        .args(worktrees)
        .args(more)
        .output()?;
    let total = String::from_utf8_lossy(&du.stdout);
    let total = total
        .lines()
        .last()
        .and_then(|line| line.split_whitespace().next());
    total
        .and_then(|size| size.parse().ok())
        .context("du gave no size")
}
