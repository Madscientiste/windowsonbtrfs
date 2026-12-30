//! Refuses a run on a computer that is almost full: a full disk pauses every VM on it.

use std::{env, fs, process::Command};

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
    // Such as "120 /home/me/scratch": what the lab, the worktrees and those folders may hold together, in GB.
    let Ok(limit) = fs::read_to_string(project.lab.join("disk-limit")) else {
        return Ok(());
    };
    let mut words = limit.split_whitespace();
    let most = words.next().and_then(|number| number.parse().ok());
    let most: u64 = most.context(".lab/disk-limit must start with a number of GB")?;
    let used = used_mb(project, words)?;
    if used > most * 1024 {
        bail!(
            "the lab and its folders hold {} GB, over the limit of {most} GB: remove old files first",
            used / 1024
        );
    }
    Ok(())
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
