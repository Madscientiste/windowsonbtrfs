//! Refuses a run on a computer that is almost full: a full disk pauses every VM on it.

use std::{env, fs, path::Path, process::Command};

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
    let file = project.lab.join("disk-limit");
    if !file.exists() {
        return Ok(());
    }
    let limit = fs::read_to_string(file).context("can't read .lab/disk-limit")?;
    let mut words = limit.split_whitespace();
    let most = words.next().and_then(|number| number.parse().ok());
    let most: u64 = most.context(".lab/disk-limit must start with a number of GB")?;
    let folders: Vec<_> = words.collect();
    if let Some(gone) = folders.iter().find(|folder| !Path::new(folder).is_dir()) {
        bail!(".lab/disk-limit names the folder {gone}, and there is none. Write its full path");
    }
    let used = used_mb(project, &folders)?;
    if used > most * 1024 {
        bail!(
            "the lab and its folders hold {} GB, over the limit of {most} GB: remove old files first",
            used / 1024
        );
    }
    Ok(())
}

fn used_mb(project: &Project, more: &[&str]) -> Result<u64> {
    let git = Command::new("git")
        .current_dir(&project.root)
        .args(["worktree", "list", "--porcelain"])
        .output()?;
    let worktrees = String::from_utf8_lossy(&git.stdout);
    let worktrees = worktrees
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "));
    let folders = worktrees.chain(more.iter().copied()).map(Path::new);
    sum_mb(folders.chain([project.lab.as_path()]))
}

/// Counts a folder inside another one only once, follows a link, and leaves out what this user can't read.
fn sum_mb<'a>(folders: impl Iterator<Item = &'a Path>) -> Result<u64> {
    let du = Command::new("du")
        .args(["-scD", "--block-size=1M"])
        .args(folders)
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_folder_behind_a_link_counts() {
        let dir = tempfile::tempdir().unwrap();
        let (real, link) = (dir.path().join("real"), dir.path().join("link"));
        fs::create_dir(&real).unwrap();
        fs::write(real.join("big"), "x".repeat(3 << 20)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(sum_mb([link.as_path()].into_iter()).unwrap() >= 3);
    }
}
