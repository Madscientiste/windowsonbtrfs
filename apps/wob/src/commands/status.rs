use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use serde::Serialize;

use crate::{
    builds, disk,
    event::Event,
    host,
    lanes::{self, Slot},
    project::Project,
    ui::Ui,
};

#[derive(Serialize)]
pub struct StatusReport {
    pub lanes_used: usize,
    pub lanes_limit: usize,
    pub running: Vec<Slot>,
    pub waiting: Vec<Slot>,
    pub disk: DiskStatus,
    pub vms: Vec<Entry>,
    pub builds: Vec<Entry>,
    pub runs: Vec<RunEntry>,
}

#[derive(Serialize)]
pub struct DiskStatus {
    pub used_mb: Option<u64>,
    pub used_age_secs: Option<u64>,
    pub limit_gb: Option<u64>,
    pub free_gb: Option<u64>,
    pub folders: Vec<(String, u64)>,
}

#[derive(Serialize)]
pub struct Entry {
    pub name: String,
    pub is_wob: bool,
    pub size_mb: u64,
    pub age_secs: u64,
    pub detail: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Pass,
    Fail,
    NoResult,
    Running,
    Unknown,
}

#[derive(Serialize)]
pub struct RunEntry {
    pub task: String,
    pub state: RunState,
    pub seconds: u64,
    pub age_secs: u64,
    pub log: String,
}

pub fn run(project: &Project, ui: &dyn Ui) -> Result<bool> {
    let report = collect(project)?;
    ui.emit(&Event::Status(&report));
    Ok(true)
}

/// Read-only snapshot of the lab. Never writes or deletes files.
pub fn collect(project: &Project) -> Result<StatusReport> {
    let now = SystemTime::now();
    let lanes = lanes::inspect(project)?;
    let limit_gb = disk::limit(project).ok().flatten().map(|(gb, _)| gb);
    let cached = disk::cached_used(project);
    let (vms, builds) = (collect_vms(project, now)?, collect_builds(project, now));
    let folders = [
        ("vms", vms.iter().map(|v| v.size_mb).sum()),
        ("iso", dir_mb(&project.lab.join("iso"), 2)),
        ("builds", builds.iter().map(|b| b.size_mb).sum()),
    ]
    .into_iter()
    .filter(|&(_, mb)| mb > 0)
    .map(|(n, mb)| (n.into(), mb))
    .collect();
    let disk = DiskStatus {
        used_mb: cached.map(|(mb, _)| mb),
        used_age_secs: cached.map(|(_, a)| a),
        limit_gb,
        free_gb: host::free_gb(&project.lab),
        folders,
    };
    let runs = collect_runs(project, now);
    Ok(StatusReport {
        lanes_used: lanes.used,
        lanes_limit: lanes.limit,
        running: lanes.running,
        waiting: lanes.waiting,
        disk,
        vms,
        builds,
        runs,
    })
}

fn age_of(project: &Project, dir: &Path, now: SystemTime) -> u64 {
    let m = builds::last_used(project, dir)
        .or_else(|| fs::metadata(dir).and_then(|m| m.modified()).ok());
    now.duration_since(m.unwrap_or(UNIX_EPOCH))
        .unwrap_or_default()
        .as_secs()
}

fn collect_vms(project: &Project, now: SystemTime) -> Result<Vec<Entry>> {
    let mut out: Vec<_> = project
        .vms()?
        .into_iter()
        .map(|(name, windows)| {
            let dir = project.lab.join("vms").join(&name);
            let tag = fs::read_to_string(dir.join("build")).unwrap_or_default();
            let is_wob =
                builds::is_wob_tag(tag.trim()) && name.ends_with(&format!("-{}", tag.trim()));
            let detail = if is_wob { "wob VM".into() } else { windows };
            Entry {
                name,
                is_wob,
                size_mb: dir_mb(&dir, 2),
                age_secs: age_of(project, &dir, now),
                detail,
            }
        })
        .collect();
    out.sort_by_key(|e| (e.is_wob, e.age_secs));
    Ok(out)
}

fn collect_builds(project: &Project, now: SystemTime) -> Vec<Entry> {
    let mut out: Vec<_> = fs::read_dir(&project.lab)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path
                .is_dir()
                .then(|| e.file_name().to_string_lossy().into_owned())?;
            let tag = name
                .strip_prefix("winbtrfs-")
                .or_else(|| name.strip_prefix("bootloader-"))?;
            builds::is_wob_tag(tag).then(|| Entry {
                name,
                is_wob: true,
                size_mb: dir_mb(&path, 2),
                age_secs: age_of(project, &path, now),
                detail: "wob build".into(),
            })
        })
        .collect();
    out.sort_by_key(|e| e.age_secs);
    out
}

fn collect_runs(project: &Project, now: SystemTime) -> Vec<RunEntry> {
    let mut files: Vec<_> = fs::read_dir(project.lab.join("logs"))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "log"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    files.truncate(10);

    let (locks, mut live) = (project.lab.join("locks"), HashSet::new());
    let epoch = |t: SystemTime| t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let now_s = epoch(now);
    files
        .into_iter()
        .map(|(mtime, path)| {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let (start_s, screen, task) = parse_log_name(&stem);
            let age_secs = now.duration_since(mtime).unwrap_or_default().as_secs();
            let (state, seconds) = read_result_marker(&path).unwrap_or_else(|| {
                let locked = |n| {
                    File::open(locks.join(format!("screen-{n}")))
                        .is_ok_and(|f| f.try_lock().is_err())
                };
                if let Some(n) = screen
                    && live.insert(n)
                    && locked(n)
                {
                    (
                        RunState::Running,
                        start_s.map_or(0, |s| now_s.saturating_sub(s)),
                    )
                } else {
                    (
                        RunState::Unknown,
                        start_s.map_or(0, |s| epoch(mtime).saturating_sub(s)),
                    )
                }
            });
            RunEntry {
                task,
                state,
                seconds,
                age_secs,
                log: path.to_string_lossy().into_owned(),
            }
        })
        .collect()
}

fn parse_log_name(stem: &str) -> (Option<u64>, Option<u16>, String) {
    let parts: Vec<&str> = stem.split('-').collect();
    let Some(epoch) = parts.first().and_then(|s| s.parse().ok()) else {
        return (None, None, stem.to_owned());
    };
    let screen = parts.get(1).and_then(|s| s.parse().ok());
    let rest = &parts[1 + usize::from(screen.is_some())..];
    let mut task = match rest {
        [p @ ("test" | "build"), tail @ ..] if !tail.is_empty() => {
            format!("{p} {}", tail.join("-"))
        }
        [] => stem.to_owned(),
        _ => rest.join("-"),
    };
    if let Some(base) = task.strip_suffix("-again") {
        task = format!("{base} again");
    }
    (Some(epoch), screen, task)
}

/// Reads the runner's final line, such as `wob: passed (Ns)`, without guessing from test output.
fn read_result_marker(path: &Path) -> Option<(RunState, u64)> {
    let mut file = File::open(path).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(512);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let last = text.lines().rev().find(|l| !l.trim().is_empty())?.trim();
    let rest = last.strip_prefix("wob: ")?;
    let (state, secs) = match rest.strip_prefix("passed (") {
        Some(s) => (RunState::Pass, s),
        None if rest.starts_with("no") => (RunState::NoResult, rest.strip_prefix("no result (")?),
        None => (RunState::Fail, rest.strip_prefix("failed (")?),
    };
    Some((state, secs.strip_suffix("s)")?.parse().ok()?))
}

/// Fast allocated size in MB up to `depth` levels deep (avoids slow recursive `du`).
fn dir_mb(path: &Path, depth: usize) -> u64 {
    let mut total = 0u64;
    for e in fs::read_dir(path).ok().into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_file() {
            total += file_bytes(&m);
        } else if m.is_dir() && depth > 1 {
            total += dir_mb(&e.path(), depth - 1) << 20;
        }
    }
    total >> 20
}

fn file_bytes(m: &fs::Metadata) -> u64 {
    #[cfg(unix)]
    return std::os::unix::fs::MetadataExt::blocks(m) * 512;
    #[cfg(not(unix))]
    return m.len();
}
