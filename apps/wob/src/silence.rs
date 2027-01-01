//! Stops a run that gives no sign of life, and says where it got stuck.

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result};

use crate::{
    port::{cut_power, picture},
    project::Project,
    stop,
    ui::theme::sanitize,
};

/// In seconds. Of the finished runs in the lab, only `windows-update` was quiet for more than 376 s.
const QUIET: u64 = 600;

/// How long a run may be quiet, when its tests ask for `more` seconds in their `test.toml`.
pub fn limit(more: u64) -> Result<Duration> {
    let quiet = match env::var("WOB_SILENCE") {
        Ok(text) => text.parse().context("WOB_SILENCE must be a number")?,
        Err(_) => QUIET,
    };
    Ok(Duration::from_secs(quiet + more))
}

pub struct Silence<'a> {
    pub project: &'a Project,
    pub log: &'a Path,
    /// The folder of the run. Each start of Windows, each picture and each word of a test changes a file there.
    pub run: &'a Path,
    pub limit: Option<Duration>,
}

impl Silence<'_> {
    pub fn is_over(&self) -> bool {
        let last = self.files().into_iter().map(|(at, _)| at).max();
        let quiet = last.and_then(|last| last.elapsed().ok());
        self.limit.is_some_and(|limit| quiet > Some(limit))
    }

    /// Stops the script and its VMs. Returns what to tell about it.
    pub fn stop(&self, script: u32) -> String {
        let step = self.last_step(&["log", "txt"], SystemTime::UNIX_EPOCH);
        let now = SystemTime::now();
        let shot = self.log.with_extension("png");
        let mut files = format!("See {}", self.log.display());
        let sockets = self.newest(&["qmp.sock"]);
        let mut patience = 0;
        for vm in sockets.iter().filter_map(|(_, socket)| socket.parent()) {
            if !shot.is_file() && picture(self.project, vm, &shot) {
                files += &format!(" and {}", shot.display());
            }
            // It only says something about a full disk.
            files += &cut_power(self.project, vm).unwrap_or_default();
            // Without its VM, `vm.sh` ends by itself, and first takes what the job wrote from its disk.
            patience = 10;
        }
        stop::end(script, self.run, patience);
        let results = self.last_step(&["results.txt", "output.txt"], now);
        let step = results.or(step).unwrap_or("none".into());
        let seconds = self.limit.unwrap_or_default().as_secs();
        format!("no sign of life for {seconds} s. Last step: {step}. {files}")
    }

    /// The last line of the newest text that has one.
    fn last_step(&self, ends: &[&str], after: SystemTime) -> Option<String> {
        let texts = self.newest(ends);
        texts
            .iter()
            .filter(|(at, _)| *at > after)
            .find_map(|(_, path)| {
                let text = String::from_utf8_lossy(&fs::read(path).ok()?).replace('\0', "");
                let mut lines = text.lines().map(|line| sanitize(line).trim().to_owned());
                lines.rfind(|line| !line.is_empty())
            })
    }

    fn newest(&self, ends: &[&str]) -> Vec<(SystemTime, PathBuf)> {
        let mut files = self.files();
        let is = |path: &Path| ends.iter().any(|end| path.to_string_lossy().ends_with(end));
        files.retain(|(_, path)| is(path));
        files.sort();
        files.reverse();
        files
    }

    fn files(&self) -> Vec<(SystemTime, PathBuf)> {
        let mut files = Vec::new();
        add(&mut files, self.log.to_owned());
        add(&mut files, self.run.to_owned());
        files
    }
}

/// Adds the file, or all files in the folder, each with its last change.
fn add(files: &mut Vec<(SystemTime, PathBuf)>, path: PathBuf) {
    // A file can go away meanwhile.
    let Ok(about) = path.symlink_metadata() else {
        return;
    };
    if about.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            add(files, entry.path());
        }
        return;
    }
    // Windows always writes on its own disk, also when the test hangs. On the disk of the job, only the test writes.
    let kind = path.extension().unwrap_or_default();
    let disk = ["qcow2", "raw", "img"].iter().any(|disk| kind == *disk);
    if (!disk || path.ends_with("job.img"))
        && let Ok(at) = about.modified()
    {
        files.push((at, path));
    }
}
