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
    Ok(StatusReport {
        lanes_used: lanes.used,
        lanes_limit: lanes.limit,
        running: lanes.running,
        waiting: lanes.waiting,
        disk,
        vms,
        builds,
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
