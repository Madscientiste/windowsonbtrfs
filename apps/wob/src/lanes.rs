//! Shares the computer's few places for VMs between everyone who tests on it.

use std::{
    collections::{HashMap, VecDeque},
    fs::{self, File},
    path::Path,
    sync::{Mutex, mpsc},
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

/// Inspects active lanes, unmanaged lab VMs, and queued processes without creating or editing files.
pub fn inspect(project: &Project) -> Result<Snapshot> {
    let locks = project.lab.join("locks");
    let mut held = Vec::new();
    for number in 1..=LIMIT {
        let path = locks.join(format!("lane-{number}"));
        if let Ok(file) = File::open(&path)
            && file.try_lock().is_err()
        {
            let pid = fs::read_to_string(&path)
                .unwrap_or_default()
                .trim()
                .parse()
                .unwrap_or(0);
            held.push(pid);
        }
    }
    let queue_busy = File::open(locks.join("queue")).is_ok_and(|f| f.try_lock().is_err());

    let skip_vms = std::env::var_os("WOB_COUNT_VMS").is_some_and(|count| count == "0");
    let mut running = Vec::new();
    let mut waiting = Vec::new();
    let mut vms = Vec::new();
    if !skip_vms && let Ok(mut system) = System::new() {
        let kind = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always);
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let parent = |pid: Pid| system.process(pid).and_then(|p| p.parent());
        for &pid in &held {
            let task = describe_pid(&system, pid).unwrap_or_else(|| "wob".into());
            running.push(Slot {
                task,
                who: owner_of(pid),
                pid,
            });
        }
        let held_set: std::collections::HashSet<u32> = held.iter().copied().collect();
        let me = std::process::id();
        for proc in system
            .processes()
            .values()
            .filter(|p| p.thread_kind().is_none())
        {
            let words: Vec<_> = proc.cmd().iter().map(|w| w.to_string_lossy()).collect();
            if is_lab_vm(&words) {
                let ancestors: Vec<u32> = std::iter::successors(proc.parent(), |pid| parent(*pid))
                    .map(Pid::as_u32)
                    .collect();
                if !ancestors.iter().any(|pid| held_set.contains(pid)) {
                    let vm_name = words
                        .windows(2)
                        .find(|p| p[0] == "-name")
                        .map_or("lab VM", |p| p[1].as_ref());
                    let pid = proc.pid().as_u32();
                    running.push(Slot {
                        task: format!("qemu ({vm_name})"),
                        who: owner_of(pid),
                        pid,
                    });
                }
                vms.push(ancestors);
            } else if queue_busy
                && proc.pid().as_u32() != me
                && !held_set.contains(&proc.pid().as_u32())
                && is_wob_cmd(&words)
            {
                let pid = proc.pid().as_u32();
                waiting.push(Slot {
                    task: short_cmd(&words),
                    who: owner_of(pid),
                    pid,
                });
            }
        }
        if queue_busy && waiting.is_empty() {
            waiting.push(Slot {
                task: "waiting for a VM place".into(),
                who: String::new(),
                pid: 0,
            });
        }
    } else {
        for &pid in &held {
            running.push(Slot {
                task: "wob".into(),
                who: owner_of(pid),
                pid,
            });
        }
    }
    Ok(Snapshot {
        used: taken(&held, &vms),
        limit: LIMIT,
        running,
        waiting,
    })
}

fn describe_pid(system: &System, pid: u32) -> Option<String> {
    let proc = system.process(Pid::from_u32(pid))?;
    let words: Vec<_> = proc.cmd().iter().map(|w| w.to_string_lossy()).collect();
    Some(short_cmd(&words))
}

fn is_wob_cmd(words: &[std::borrow::Cow<'_, str>]) -> bool {
    let bin = words.first().map_or("", AsRef::as_ref);
    (bin == "wob" || bin.ends_with("/wob"))
        && words
            .get(1)
            .is_some_and(|sub| matches!(sub.as_ref(), "test" | "prove" | "try" | "build"))
}

fn short_cmd(words: &[std::borrow::Cow<'_, str>]) -> String {
    let Some((first, rest)) = words.split_first() else {
        return "wob".into();
    };
    let name = Path::new(first.as_ref())
        .file_name()
        .map_or(first.as_ref(), |n| n.to_str().unwrap_or(first.as_ref()));
    if rest.is_empty() {
        name.to_owned()
    } else {
        format!("{name} {}", rest.join(" "))
    }
}

#[cfg(unix)]
fn owner_of(pid: u32) -> String {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = fs::metadata(format!("/proc/{pid}")) else {
        return String::new();
    };
    let uid = meta.uid();
    if let Ok(passwd) = fs::read_to_string("/etc/passwd") {
        let uid_str = uid.to_string();
        for line in passwd.lines() {
            let mut cols = line.split(':');
            if let (Some(name), Some(_), Some(id)) = (cols.next(), cols.next(), cols.next())
                && id == uid_str
            {
                return name.to_owned();
            }
        }
    }
    format!("uid {uid}")
}

#[cfg(not(unix))]
fn owner_of(_pid: u32) -> String {
    String::new()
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
        let queue = File::create(locks.join("queue"))?;
        let mut first = false;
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

fn vm_owners() -> Result<Vec<Vec<u32>>> {
    // For the tests of `wob` itself: they start no VM, and would wait for real ones.
    if std::env::var_os("WOB_COUNT_VMS").is_some_and(|count| count == "0") {
        return Ok(Vec::new());
    }
    let Ok(mut system) = System::new() else {
        bail!("can't count the running VMs");
    };
    let commands = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, commands);
    let parent = |pid: Pid| system.process(pid).and_then(|process| process.parent());
    Ok(system
        .processes()
        .values()
        .filter(|process| process.thread_kind().is_none())
        .filter(|process| {
            let words: Vec<_> = process
                .cmd()
                .iter()
                .map(|word| word.to_string_lossy())
                .collect();
            is_lab_vm(&words)
        })
        .map(|process| {
            std::iter::successors(process.parent(), |pid| parent(*pid))
                .map(Pid::as_u32)
                .collect()
        })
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
