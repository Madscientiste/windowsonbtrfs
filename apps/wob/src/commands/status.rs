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
    let free_gb = host::free_gb(&project.lab);
    let vms = collect_vms(project, now)?;
    let builds = collect_builds(project, now);
    let folders = [
        ("vms", vms.iter().map(|v| v.size_mb).sum()),
        ("iso", dir_mb(&project.lab.join("iso"), 2)),
        ("builds", builds.iter().map(|b| b.size_mb).sum()),
    ]
    .into_iter()
    .filter(|(_, mb)| *mb > 0)
    .map(|(name, mb)| (name.into(), mb))
    .collect();
    let runs = collect_runs(project, now);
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

fn entry_age(project: &Project, dir: &Path, now: SystemTime) -> u64 {
    let modified = builds::last_used(project, dir)
        .or_else(|| fs::metadata(dir).and_then(|m| m.modified()).ok())
        .unwrap_or(UNIX_EPOCH);
    now.duration_since(modified).unwrap_or_default().as_secs()
}

fn collect_vms(project: &Project, now: SystemTime) -> Result<Vec<Entry>> {
    let mut out: Vec<_> = project
        .vms()?
        .into_iter()
        .map(|(name, windows)| {
            let dir = project.lab.join("vms").join(&name);
            let build = fs::read_to_string(dir.join("build")).unwrap_or_default();
            let tag = build.trim();
            let is_wob = builds::is_wob_tag(tag) && name.ends_with(&format!("-{tag}"));
            let detail = if is_wob { "wob VM".into() } else { windows };
            Entry {
                name,
                is_wob,
                size_mb: dir_mb(&dir, 2),
                age_secs: entry_age(project, &dir, now),
                detail,
            }
        })
        .collect();
    out.sort_by_key(|e| (e.is_wob, e.age_secs));
    Ok(out)
}

fn collect_builds(project: &Project, now: SystemTime) -> Vec<Entry> {
    let Ok(entries) = fs::read_dir(&project.lab) else {
        return Vec::new();
    };
    let mut out: Vec<_> = entries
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
                age_secs: entry_age(project, &path, now),
                detail: "wob build".into(),
            })
        })
        .collect();
    out.sort_by_key(|e| e.age_secs);
    out
}

fn collect_runs(project: &Project, now: SystemTime) -> Vec<RunEntry> {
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

    let locks = project.lab.join("locks");
    let now_s = epoch_secs(now);
    let mut live = HashSet::new();
    files
        .into_iter()
        .map(|(mtime, path)| {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let (start_s, screen, task) = parse_log_name(&stem);
            let age_secs = now.duration_since(mtime).unwrap_or_default().as_secs();
            let (state, seconds) = read_result_marker(&path).unwrap_or_else(|| {
                if let Some(n) = screen
                    && live.insert(n)
                    && File::open(locks.join(format!("screen-{n}")))
                        .is_ok_and(|f| f.try_lock().is_err())
                {
                    return (
                        RunState::Running,
                        start_s.map_or(0, |s| now_s.saturating_sub(s)),
                    );
                }
                (
                    RunState::Unknown,
                    start_s.map_or(0, |s| epoch_secs(mtime).saturating_sub(s)),
                )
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

fn epoch_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn parse_log_name(stem: &str) -> (Option<u64>, Option<u16>, String) {
    let parts: Vec<&str> = stem.split('-').collect();
    let Some(epoch) = parts.first().and_then(|s| s.parse().ok()) else {
        return (None, None, stem.to_owned());
    };
    let screen = parts.get(1).and_then(|s| s.parse().ok());
    let rest = &parts[1 + usize::from(screen.is_some())..];
    let mut task = match rest.first().copied() {
        Some(p @ ("test" | "build")) if rest.len() > 1 => format!("{p} {}", rest[1..].join("-")),
        Some(_) => rest.join("-"),
        None => stem.to_owned(),
    };
    if let Some(base) = task.strip_suffix("-again") {
        task = format!("{base} again");
    }
    (Some(epoch), screen, task)
}

/// Reads the runner's final `wob: passed (Ns)` or `wob: failed (Ns)` line without guessing from test output.
fn read_result_marker(path: &Path) -> Option<(RunState, u64)> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(512))).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let rest = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())?
        .trim()
        .strip_prefix("wob: ")?;
    let (state, secs) = match rest.strip_prefix("passed (") {
        Some(s) => (RunState::Pass, s),
        None => (RunState::Fail, rest.strip_prefix("failed (")?),
    };
    Some((state, secs.strip_suffix("s)")?.parse().ok()?))
}

/// Fast allocated size in MB up to `depth` levels deep (avoids slow recursive `du`).
fn dir_mb(path: &Path, depth: usize) -> u64 {
    fn bytes(path: &Path, depth: usize) -> u64 {
        let Ok(entries) = fs::read_dir(path) else {
            return 0;
        };
        entries
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                if m.is_file() {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt;
                        Some(m.blocks() * 512)
                    }
                    #[cfg(not(unix))]
                    {
                        Some(m.len())
                    }
                } else {
                    (m.is_dir() && depth > 1).then(|| bytes(&e.path(), depth - 1))
                }
            })
            .sum()
    }
    bytes(path, depth) / (1024 * 1024)
}
