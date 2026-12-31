//! Refuses a run on a computer that is almost full: a full disk pauses every VM on it.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

use anyhow::{Context, Result, bail};

use crate::{
    host,
    project::{Project, git},
};

/// Room for 4 VMs that each write a few GB.
const FREE_GB: u64 = 25;

pub fn check(project: &Project) -> Result<()> {
    let least = match env::var("WOB_FREE_GB") {
        Ok(number) => number.parse().context("WOB_FREE_GB must be a number")?,
        Err(_) => FREE_GB,
    };
    for folder in places(&project.lab) {
        if let Some(free) = host::free_gb(&folder)
            && free < least
        {
            bail!(
                "only {free} GB is free on the disk of {}, and a run needs {least} GB: remove old files first",
                folder.display()
            );
        }
    }
    let Some((most, more)) = limit(project)? else {
        return Ok(());
    };
    let used = used_mb(&project.lab, &more)?;
    let _ = fs::write(
        project.lab.join("disk-used"),
        format!(
            "{used}
"
        ),
    );
    if used > most * 1024 {
        bail!(
            "the lab and its folders hold {} GB, over the limit of {most} GB: remove old files first",
            used / 1024
        );
    }
    Ok(())
}

/// Reads `.lab/disk-limit`, such as "180 /home/me/scratch": what the lab, the worktrees and those folders may hold
/// together, in GB.
pub fn limit(project: &Project) -> Result<Option<(u64, Vec<String>)>> {
    let file = project.lab.join("disk-limit");
    if !file.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(file).context("can't read .lab/disk-limit")?;
    let mut words = text.split_whitespace();
    let most = words.next().and_then(|number| number.parse().ok());
    let most = most.context(".lab/disk-limit must start with a number of GB")?;
    let folders: Vec<_> = words.map(str::to_owned).collect();
    if let Some(gone) = folders.iter().find(|folder| !Path::new(folder).is_dir()) {
        bail!(".lab/disk-limit names the folder {gone}, and there is none. Write its full path");
    }
    Ok(Some((most, folders)))
}

/// Returns the last measured total in MB and its age in seconds, without running `du`.
pub fn cached_used(project: &Project) -> Option<(u64, u64)> {
    let path = project.lab.join("disk-used");
    let mb: u64 = fs::read_to_string(&path).ok()?.trim().parse().ok()?;
    let age = SystemTime::now()
        .duration_since(fs::metadata(&path).ok()?.modified().ok()?)
        .ok()?
        .as_secs();
    Some((mb, age))
}

fn used_mb(lab: &Path, more: &[String]) -> Result<u64> {
    let worktrees = git(&["worktree", "list", "--porcelain"])?;
    let worktrees = worktrees
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "));
    let folders = worktrees
        .chain(more.iter().map(String::as_str))
        .map(Path::new);
    let places = places(lab);
    sum_mb(folders.chain(places.iter().map(PathBuf::as_path)))
}

/// The lab, and each folder in it that is a link, such as `.lab/vms` on a second disk.
fn places(lab: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(lab).into_iter().flatten().flatten();
    let paths = entries.map(|entry| entry.path());
    let links = paths.filter(|path| path.is_symlink() && path.is_dir());
    [lab.to_owned()].into_iter().chain(links).collect()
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
    fn a_part_of_the_lab_behind_a_link_counts_once() {
        let dir = tempfile::tempdir().unwrap();
        let (real, lab) = (dir.path().join("disk2"), dir.path().join("lab"));
        fs::create_dir_all(real.join("vms")).unwrap();
        fs::create_dir(&lab).unwrap();
        fs::write(real.join("vms/big"), "x".repeat(3 << 20)).unwrap();
        // The second link shows the same files, and the third one leads nowhere.
        for (name, to) in [("vms", "vms"), ("same", "vms"), ("gone", "gone")] {
            std::os::unix::fs::symlink(real.join(to), lab.join(name)).unwrap();
        }
        let linked = dir.path().join("linked-lab");
        std::os::unix::fs::symlink(&lab, &linked).unwrap();
        for lab in [&lab, &linked] {
            let places = places(lab);
            assert_eq!(places.len(), 3, "{places:?}");
            let sum = sum_mb(places.iter().map(PathBuf::as_path)).unwrap();
            assert!((3..6).contains(&sum), "{sum}");
        }
    }
}
