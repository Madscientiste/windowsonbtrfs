use std::{
    fs,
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
    Running,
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
    let limit_gb = disk::limit(project)?.map(|(gb, _)| gb);
    let cached = disk::cached_used(project);
    let free_gb = host::free_gb(&project.lab);

    let vms = collect_vms(project, now)?;
    let builds = collect_builds(project, now);
    let vms_mb: u64 = vms.iter().map(|v| v.size_mb).sum();
    let builds_mb: u64 = builds.iter().map(|b| b.size_mb).sum();
    let iso_mb = dir_mb(&project.lab.join("iso"), 2);
    let mut folders = Vec::new();
    for (name, mb) in [("vms", vms_mb), ("iso", iso_mb), ("builds", builds_mb)] {
        if mb > 0 {
            folders.push((name.into(), mb));
        }
    }

    let runs = collect_runs(project, now, lanes.used > 0);
    Ok(StatusReport {
        lanes_used: lanes.used,
        lanes_limit: lanes.limit,
        running: lanes.running,
        waiting: lanes.waiting,
        disk: DiskStatus {
            used_mb: cached.map(|(mb, _)| mb),
            used_age_secs: cached.map(|(_, age)| age),
            limit_gb,
            free_gb,
            folders,
        },
        vms,
        builds,
        runs,
    })
}

fn collect_vms(project: &Project, now: SystemTime) -> Result<Vec<Entry>> {
    let mut out = Vec::new();
    for (name, windows) in project.vms()? {
        let dir = project.lab.join("vms").join(&name);
        let build = fs::read_to_string(dir.join("build")).unwrap_or_default();
        let is_wob =
            builds::is_wob_tag(build.trim()) && name.ends_with(&format!("-{}", build.trim()));
        let modified = builds::last_used(project, &dir)
            .or_else(|| fs::metadata(&dir).and_then(|m| m.modified()).ok())
            .unwrap_or(UNIX_EPOCH);
        out.push(Entry {
            name,
            is_wob,
            size_mb: dir_mb(&dir, 2),
            age_secs: now.duration_since(modified).unwrap_or_default().as_secs(),
            detail: if is_wob { "wob VM".into() } else { windows },
        });
    }
    out.sort_by_key(|e| (e.is_wob, e.age_secs));
    Ok(out)
}

fn collect_builds(project: &Project, now: SystemTime) -> Vec<Entry> {
    let Ok(entries) = fs::read_dir(&project.lab) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let tag = name
            .strip_prefix("winbtrfs-")
            .or_else(|| name.strip_prefix("bootloader-"));
        if tag.is_some_and(builds::is_wob_tag) {
            let modified = builds::last_used(project, &path)
                .or_else(|| entry.metadata().and_then(|m| m.modified()).ok())
                .unwrap_or(UNIX_EPOCH);
            out.push(Entry {
                name,
                is_wob: true,
                size_mb: dir_mb(&path, 2),
                age_secs: now.duration_since(modified).unwrap_or_default().as_secs(),
                detail: "wob build".into(),
            });
        }
    }
    out.sort_by_key(|e| e.age_secs);
    out
}

fn collect_runs(project: &Project, now: SystemTime, any_running: bool) -> Vec<RunEntry> {
    let Ok(entries) = fs::read_dir(project.lab.join("logs")) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "log"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    files.truncate(10);

    files
        .into_iter()
        .map(|(mtime, path)| {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let (start_epoch, task) = parse_log_name(&stem);
            let mtime_epoch = mtime
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let seconds = start_epoch.map_or(0, |s| mtime_epoch.saturating_sub(s));
            let age_secs = now.duration_since(mtime).unwrap_or_default().as_secs();
            let state = infer_state(&path, age_secs, any_running);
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

fn parse_log_name(stem: &str) -> (Option<u64>, String) {
    let parts: Vec<&str> = stem.split('-').collect();
    let Some(epoch) = parts.first().and_then(|s| s.parse::<u64>().ok()) else {
        return (None, stem.to_owned());
    };
    let mut rest = &parts[1..];
    while rest
        .first()
        .is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
    {
        rest = &rest[1..];
    }
    let joined = rest.join("-");
    let task = match rest.first().copied() {
        Some(prefix @ ("test" | "build")) if rest.len() > 1 => {
            format!("{prefix} {}", rest[1..].join("-"))
        }
        _ if joined.is_empty() => stem.to_owned(),
        _ => joined,
    };
    let task = match task.strip_suffix("-again") {
        Some(base) => format!("{base} again"),
        None => task,
    };
    (Some(epoch), task)
}

fn infer_state(path: &Path, age_secs: u64, any_running: bool) -> RunState {
    let Ok(bytes) = fs::read(path) else {
        return RunState::Pass;
    };
    let tail = &bytes[bytes.len().saturating_sub(4096)..];
    let text = String::from_utf8_lossy(tail);
    let failed = text.lines().any(|line| {
        !line.starts_with("known: ")
            && ["FAIL", "error:", "Windows crashed", "exit-error"]
                .iter()
                .any(|w| line.contains(w))
    });
    if failed {
        RunState::Fail
    } else if any_running && age_secs < 15 && !text.contains("Run finished:") {
        RunState::Running
    } else {
        RunState::Pass
    }
}

/// Fast allocated size in MB up to `depth` levels deep (avoids slow recursive `du`).
fn dir_mb(path: &Path, depth: usize) -> u64 {
    dir_bytes(path, depth) / (1024 * 1024)
}

fn dir_bytes(path: &Path, depth: usize) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file() {
            total += file_bytes(&meta);
        } else if meta.is_dir() && depth > 1 {
            total += dir_bytes(&entry.path(), depth - 1);
        }
    }
    total
}

#[cfg(unix)]
fn file_bytes(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.blocks() * 512
}

#[cfg(not(unix))]
fn file_bytes(meta: &fs::Metadata) -> u64 {
    meta.len()
}
