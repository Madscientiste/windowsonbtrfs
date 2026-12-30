//! Shares the computer's few places for VMs between everyone who tests on it.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc,
    },
    thread::{self, sleep},
    time::Duration,
};

use anyhow::{Result, bail};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::{disk, event::Event, project::Project, stop, ui::Ui};

/// More VMs at once make tests fail for no real reason.
pub const LIMIT: usize = 4;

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

fn wait_files(locks: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(locks)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .starts_with("wait-")
                .then(|| e.path())
        })
}

fn vm_system() -> Option<System> {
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
        .collect();
    let waiting_pids: Vec<u32> = wait_files(&locks).filter_map(|p| locked_pid(&p)).collect();
    let system = vm_system();
    let slot_for = |pid: u32| Slot {
        task: system
            .as_ref()
            .and_then(|s| describe_pid(s, pid))
            .unwrap_or_else(|| "wob".into()),
        who: owner_of(pid),
        pid,
    };
    let mut running: Vec<Slot> = held.iter().copied().map(&slot_for).collect();
    let held_set: HashSet<u32> = held.iter().copied().collect();
    let mut vms = Vec::new();
    for vm in system.as_ref().map_or_else(Vec::new, scan_lab_vms) {
        if !vm.ancestors.iter().any(|pid| held_set.contains(pid)) {
            running.push(Slot {
                task: format!("qemu ({})", vm.name),
                who: owner_of(vm.pid),
                pid: vm.pid,
            });
        }
        vms.push(vm.ancestors);
    }
    let waiting = waiting_pids.into_iter().map(&slot_for).collect();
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

static WAIT_SEQ: AtomicU64 = AtomicU64::new(0);

struct WaitMark {
    path: PathBuf,
    _lock: File,
}

impl WaitMark {
    fn create(locks: &Path) -> Result<Self> {
        let pid = std::process::id();
        let path = locks.join(format!("wait-{pid}-{}", WAIT_SEQ.fetch_add(1, Relaxed)));
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)?;
        lock.try_lock()?;
        fs::write(&path, pid.to_string())?;
        Ok(Self { path, _lock: lock })
    }
}

impl Drop for WaitMark {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Removes unlocked `wait-*` files left behind when a waiting process was killed with SIGKILL.
fn sweep_dead_waiters(locks: &Path) {
    for path in wait_files(locks) {
        if File::open(&path).is_ok_and(|f| f.try_lock().is_ok()) {
            let _ = fs::remove_file(path);
        }
    }
}

/// A place for one VM, free again when this is dropped.
pub struct Lane {
    _lock: File,
}

impl Lane {
    /// Waits until fewer than `LIMIT` places are taken, those of other programs included.
    pub fn wait(project: &Project, ui: &dyn Ui) -> Result<Self> {
        let lane = Self::wait_in(&project.lab.join("locks"), ui, vm_owners)?;
        // After the wait, because the others also fill the disk.
        disk::check(project)?;
        Ok(lane)
    }

    fn wait_in(locks: &Path, ui: &dyn Ui, vms: fn() -> Result<Vec<Vec<u32>>>) -> Result<Self> {
        fs::create_dir_all(locks)?;
        sweep_dead_waiters(locks);
        let queue = File::create(locks.join("queue"))?;
        let mut first = false;
        let mut _wait_mark = None;
        for round in 0.. {
            if stop::requested() {
                bail!("stopped");
            }
            // The first in line keeps the queue until it has a place. Otherwise a program that starts one VM
            // after the other would take each free place before it.
            first = first || queue.try_lock().is_ok();
            if first && let Some(lane) = Self::take(locks, &vms()?)? {
                return Ok(lane);
            }
            if _wait_mark.is_none() {
                _wait_mark = WaitMark::create(locks).ok();
            }
            if round == 5 {
                ui.emit(&Event::Item {
                    kind: "queue",
                    name: "waiting",
                    summary: &format!("{LIMIT} VMs are the most this computer runs at once"),
                });
            }
            sleep(Duration::from_millis(200));
        }
        unreachable!("the loop only ends with a place or an error")
    }

    fn take(locks: &Path, vms: &[Vec<u32>]) -> Result<Option<Self>> {
        let mut held = Vec::new();
        let mut free = None;
        for number in 1..=LIMIT {
            let path = locks.join(format!("lane-{number}"));
            let lock = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)?;
            if lock.try_lock().is_ok() {
                free = free.or(Some((lock, path)));
            } else {
                held.push(fs::read_to_string(path)?.trim().parse().unwrap_or(0));
            }
        }
        let Some((lock, path)) = free else {
            return Ok(None);
        };
        if taken(&held, vms) >= LIMIT {
            return Ok(None);
        }
        fs::write(path, std::process::id().to_string())?;
        Ok(Some(Self { _lock: lock }))
    }
}

/// `held` has the `wob` process of each lane. `vms` has the ancestors of each running VM.
/// A test holds its lane between two starts of its VM too. A VM without a lane also counts.
fn taken(held: &[u32], vms: &[Vec<u32>]) -> usize {
    let mut lanes: HashMap<u32, usize> = HashMap::new();
    for wob in held {
        *lanes.entry(*wob).or_default() += 1;
    }
    let mut running: HashMap<u32, usize> = HashMap::new();
    let mut others = 0;
    for ancestors in vms {
        match ancestors.iter().find(|pid| lanes.contains_key(pid)) {
            Some(wob) => *running.entry(*wob).or_default() += 1,
            None => others += 1,
        }
    }
    let ours: usize = lanes
        .iter()
        .map(|(wob, lanes)| *lanes.max(running.get(wob).unwrap_or(&0)))
        .sum();
    ours + others
}

struct LabVm {
    pid: u32,
    name: String,
    ancestors: Vec<u32>,
}

fn scan_lab_vms(system: &System) -> Vec<LabVm> {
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

fn vm_owners() -> Result<Vec<Vec<u32>>> {
    if std::env::var_os("WOB_COUNT_VMS").is_some_and(|c| c == "0") {
        return Ok(Vec::new());
    }
    let Some(system) = vm_system() else {
        bail!("can't count the running VMs");
    };
    Ok(scan_lab_vms(&system)
        .into_iter()
        .map(|v| v.ancestors)
        .collect())
}

fn is_lab_vm(command: &[impl AsRef<str>]) -> bool {
    let program = command.first().map_or("", |word| word.as_ref());
    program.contains("qemu-system")
        && command
            .windows(2)
            .any(|pair| pair[0].as_ref() == "-name" && pair[1].as_ref().starts_with("lab-"))
}

/// Does `work` for each item, at most `width` at once, and gives each result to `done` in this thread.
pub fn each<T: Send, R: Send>(
    width: usize,
    items: Vec<T>,
    work: impl Fn(T) -> R + Sync,
    mut done: impl FnMut(R),
) {
    let items = Mutex::new(VecDeque::from(items));
    let (sender, results) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..width.max(1) {
            let (sender, items, work) = (sender.clone(), &items, &work);
            scope.spawn(move || {
                loop {
                    // Apart from the work, so that the list is free again meanwhile.
                    let item = items.lock().unwrap().pop_front();
                    let Some(item) = item else { break };
                    let _ = sender.send(work(item));
                }
            });
        }
        drop(sender);
        results.into_iter().for_each(&mut done);
    });
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use super::*;

    struct Quiet;

    impl Ui for Quiet {
        fn emit(&self, _: &Event) {}
    }

    #[test]
    fn a_vm_in_its_lane_counts_once() {
        assert_eq!(taken(&[10], &[vec![12, 11, 10, 1]]), 1);
    }

    #[test]
    fn a_lane_counts_while_its_vm_is_off() {
        assert_eq!(taken(&[10, 10], &[vec![11, 10, 1]]), 2);
    }

    #[test]
    fn vms_of_others_and_extra_vms_count_too() {
        assert_eq!(taken(&[10], &[vec![10], vec![10], vec![7, 1]]), 3);
    }

    #[test]
    fn only_vms_of_the_lab_count() {
        assert!(is_lab_vm(&["qemu-system-x86_64", "-name", "lab-vm"]));
        assert!(!is_lab_vm(&[
            "/usr/bin/qemu-system-x86_64",
            "-name",
            "guest=gh-runner"
        ]));
        assert!(!is_lab_vm(&[
            "timeout",
            "60m",
            "qemu-system-x86_64",
            "-name",
            "lab-vm"
        ]));
    }

    #[test]
    fn a_place_is_free_again_when_its_test_ends() {
        let locks = tempfile::tempdir().unwrap();
        let other = vec![vec![1]];
        let take = || Lane::take(locks.path(), &other).unwrap();
        // A program that another test starts right now holds a copy of a lock for a moment.
        let soon = || {
            (0..50).find_map(|_| {
                sleep(Duration::from_millis(20));
                take()
            })
        };
        let mut lanes: Vec<_> = (1..LIMIT).map(|_| soon().unwrap()).collect();
        assert!(take().is_none());
        lanes.pop();
        assert!(soon().is_some());
    }

    #[test]
    fn the_first_in_line_keeps_its_turn() {
        let dir = tempfile::tempdir().unwrap();
        let locks = dir.path();
        let nobody = || Ok(Vec::new());
        let wait = move || Lane::wait_in(locks, &Quiet, nobody).unwrap();
        let queue_is_free = || {
            let queue = File::create(locks.join("queue")).unwrap();
            queue.try_lock().is_ok()
        };
        let mut lanes: Vec<_> = (0..LIMIT).map(|_| wait()).collect();
        let kept = std::thread::scope(|scope| {
            let first = scope.spawn(wait);
            sleep(Duration::from_millis(300));
            let kept = (0..100).all(|_| {
                sleep(Duration::from_millis(5));
                !queue_is_free()
            });
            // Before the check: the scope would wait for ever for a thread that has no place.
            lanes.pop();
            first.join().unwrap();
            kept
        });
        assert!(kept);
        assert!((0..50).any(|_| {
            sleep(Duration::from_millis(20));
            queue_is_free()
        }));
    }

    #[test]
    fn a_running_vm_is_found_with_its_owner() {
        let mut vm = std::process::Command::new("bash")
            .args([
                "-c",
                "exec -a qemu-system-test bash -c 'read; :' -name lab-test",
            ])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let ours = std::process::id();
        let found = || {
            vm_owners()
                .unwrap()
                .iter()
                .any(|owners| owners.contains(&ours))
        };
        let seen = (0..50).any(|_| {
            sleep(Duration::from_millis(20));
            found()
        });
        vm.kill().unwrap();
        vm.wait().unwrap();
        assert!(seen);
        assert!(!found());
    }

    #[test]
    fn waiter_lock_tracks_waiting_lanes_only() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project {
            root: dir.path().to_owned(),
            lab: dir.path().join(".lab"),
        };
        let locks = project.lab.join("locks");
        fs::create_dir_all(&locks).unwrap();
        let stale = locks.join("wait-99999-0");
        fs::write(&stale, "99999").unwrap();
        let wait = || Lane::wait_in(&locks, &Quiet, || Ok(Vec::new())).unwrap();
        let mut held: Vec<_> = (0..LIMIT).map(|_| wait()).collect();
        assert!(!stale.exists() && inspect(&project).unwrap().waiting.is_empty());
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
    fn everything_is_done_and_never_too_much_at_once() {
        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let mut sum = 0;
        let work = |number: u32| {
            most.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
            sleep(Duration::from_millis(5));
            now.fetch_sub(1, SeqCst);
            number
        };
        each(3, (1..=10).collect(), work, |number| sum += number);
        assert_eq!(sum, 55);
        assert!(most.into_inner() <= 3);
    }
}
