//! Shows who has a place for a VM and who waits for one, without changing anything.

use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
};

use anyhow::Result;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use super::{LIMIT, counts, is_lab_vm, taken};
use crate::project::Project;

/// One active or waiting process using or wanting a VM place.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Slot {
    pub task: String,
    pub who: String,
    pub pid: u32,
}

/// Read-only view of VM places in use and processes waiting.
pub struct Snapshot {
    pub used: usize,
    pub limit: usize,
    pub running: Vec<Slot>,
    pub waiting: Vec<Slot>,
}

fn locked_pid(path: &Path) -> Option<u32> {
    let locked = File::open(path).ok()?.try_lock().is_err();
    let text = fs::read_to_string(path).unwrap_or_default();
    locked.then(|| text.trim().parse().unwrap_or(0))
}

/// Everyone in line has the queue open, also a script that waits with `tools/lab/place.py`.
fn waiting_pids(queue: &Path) -> Vec<u32> {
    let Ok(queue) = queue.canonicalize() else {
        return Vec::new();
    };
    let list = |dir: PathBuf| fs::read_dir(dir).into_iter().flatten().flatten();
    list("/proc".into())
        .filter_map(|process| process.file_name().to_str()?.parse().ok())
        .filter(|pid| {
            list(format!("/proc/{pid}/fd").into())
                .any(|file| fs::read_link(file.path()).is_ok_and(|open| open == queue))
        })
        .collect()
}

pub fn vm_system() -> Option<System> {
    if std::env::var_os("WOB_COUNT_VMS").is_some_and(|c| c == "0") {
        return None;
    }
    let mut s = System::new().ok()?;
    let k = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always);
    s.refresh_processes_specifics(ProcessesToUpdate::All, true, k);
    Some(s)
}

/// Inspects active lanes, unmanaged lab VMs, and queued processes without creating or editing files.
pub fn inspect(project: &Project) -> Result<Snapshot> {
    let locks = project.lab.join("locks");
    let held: Vec<u32> = (1..=LIMIT)
        .filter_map(|n| locked_pid(&locks.join(format!("lane-{n}"))))
        .filter(|&owner| counts(owner))
        .collect();
    let system = vm_system();
    let slot_for = |pid: u32| Slot {
        task: system
            .as_ref()
            .and_then(|s| describe_pid(s, pid))
            .unwrap_or_else(|| "wob".into()),
        who: owner_of(pid),
        pid,
    };
    // A test with three VMs holds three places, and is one line.
    let owners: BTreeSet<u32> = held.iter().copied().collect();
    let mut running: Vec<Slot> = owners.iter().copied().map(&slot_for).collect();
    let mut vms = Vec::new();
    for vm in system.as_ref().map_or_else(Vec::new, scan_lab_vms) {
        if !vm.ancestors.iter().any(|pid| owners.contains(pid)) {
            running.push(Slot {
                task: format!("qemu ({})", vm.name),
                who: owner_of(vm.pid),
                pid: vm.pid,
            });
        }
        vms.push(vm.ancestors);
    }
    let waiting = waiting_pids(&locks.join("queue"));
    let waiting = waiting.into_iter().map(&slot_for).collect();
    Ok(Snapshot {
        used: taken(&held, &vms),
        limit: LIMIT,
        running,
        waiting,
    })
}

fn describe_pid(system: &System, pid: u32) -> Option<String> {
    let cmd = system.process(Pid::from_u32(pid))?.cmd();
    let (first, rest) = cmd.split_first()?;
    let first = first.to_string_lossy();
    let name = Path::new(first.as_ref())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&first);
    if rest.is_empty() {
        Some(name.to_owned())
    } else {
        let args: Vec<_> = rest.iter().map(|w| w.to_string_lossy()).collect();
        Some(format!("{name} {}", args.join(" ")))
    }
}

#[cfg(unix)]
fn owner_of(pid: u32) -> String {
    let Ok(meta) = fs::metadata(format!("/proc/{pid}")) else {
        return String::new();
    };
    let uid = std::os::unix::fs::MetadataExt::uid(&meta).to_string();
    fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|p| {
            p.lines().find_map(|l| {
                let mut c = l.split(':');
                let (name, _, id) = (c.next()?, c.next()?, c.next()?);
                (id == uid).then(|| name.to_owned())
            })
        })
        .unwrap_or_else(|| format!("uid {uid}"))
}

#[cfg(not(unix))]
fn owner_of(_pid: u32) -> String {
    String::new()
}

pub struct LabVm {
    pid: u32,
    name: String,
    pub ancestors: Vec<u32>,
}

pub fn scan_lab_vms(system: &System) -> Vec<LabVm> {
    let parent = |pid: Pid| system.process(pid).and_then(|p| p.parent());
    system
        .processes()
        .values()
        .filter(|p| p.thread_kind().is_none())
        .filter_map(|p| {
            let w: Vec<_> = p.cmd().iter().map(|s| s.to_string_lossy()).collect();
            if !is_lab_vm(&w) {
                return None;
            }
            let name = w
                .windows(2)
                .find(|x| x[0] == "-name")
                .map_or("lab VM", |x| x[1].as_ref())
                .to_owned();
            let ancestors = std::iter::successors(p.parent(), |pid| parent(*pid))
                .map(Pid::as_u32)
                .collect();
            Some(LabVm {
                pid: p.pid().as_u32(),
                name,
                ancestors,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::{thread::sleep, time::Duration};

    use super::*;
    use crate::{
        lanes::{Lane, Waiting},
        ui::Recorder,
    };

    #[test]
    fn only_who_is_in_line_waits() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project {
            root: dir.path().to_owned(),
            lab: dir.path().join(".lab"),
        };
        let locks = project.lab.join("locks");
        fs::create_dir_all(&locks).unwrap();
        let wait = || {
            let nobody = || Ok(Vec::new());
            Lane::wait_in(&locks, &Recorder::default(), 1, nobody, &Waiting::default()).unwrap()
        };
        let mut held: Vec<_> = (0..LIMIT).map(|_| wait()).collect();
        assert!(inspect(&project).unwrap().waiting.is_empty());
        std::thread::scope(|s| {
            let q = s.spawn(wait);
            assert!((0..50).any(|_| {
                sleep(Duration::from_millis(20));
                inspect(&project).unwrap().waiting.len() == 1
            }));
            held.pop();
            q.join().unwrap();
        });
        assert!(inspect(&project).unwrap().waiting.is_empty());
    }

    #[test]
    fn a_place_without_its_script_shows_no_script() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project {
            root: dir.path().to_owned(),
            lab: dir.path().to_owned(),
        };
        let locks = dir.path().join("locks");
        fs::create_dir(&locks).unwrap();
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        gone.wait().unwrap();
        let mut held = Vec::new();
        // The two places of one test are one line.
        for (number, owner) in [
            (1, gone.id()),
            (2, std::process::id()),
            (3, std::process::id()),
        ] {
            let path = locks.join(format!("lane-{number}"));
            fs::write(&path, owner.to_string()).unwrap();
            held.push(File::open(path).unwrap());
            held.last().unwrap().lock().unwrap();
        }
        let shown = inspect(&project).unwrap();
        let lines = |pid| shown.running.iter().filter(|slot| slot.pid == pid).count();
        assert_eq!((lines(gone.id()), lines(std::process::id())), (0, 1));
    }
}
