//! Shares the computer's few places for VMs between everyone who tests on it.

use std::{
    collections::{HashMap, VecDeque},
    fs::{self, File},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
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

/// The places of one test, free again when this is dropped.
pub struct Lane {
    _locks: Vec<File>,
}

/// The tests of this command that wait. The user hears it once, until nobody waits any more.
#[derive(Default)]
struct Waiting {
    count: AtomicUsize,
    told: AtomicBool,
}

impl Lane {
    /// Waits until there is room for `count` more VMs, those of other programs included.
    pub fn wait(project: &Project, ui: &dyn Ui, count: usize) -> Result<Self> {
        static WAITING: Waiting = Waiting {
            count: AtomicUsize::new(0),
            told: AtomicBool::new(false),
        };
        if std::env::var_os("WOB_PLACE").is_some() {
            bail!(
                "wob takes a place for its VM by itself, and this script already has one: start it without tools/lab/place.py"
            );
        }
        let count = count.clamp(1, LIMIT);
        let locks = project.lab.join("locks");
        let lane = Self::wait_in(&locks, ui, count, vm_owners, &WAITING)?;
        // After the wait, because the others also fill the disk.
        disk::check(project)?;
        Ok(lane)
    }

    fn wait_in(
        locks: &Path,
        ui: &dyn Ui,
        count: usize,
        vms: fn() -> Result<Vec<Vec<u32>>>,
        waiting: &Waiting,
    ) -> Result<Self> {
        waiting.count.fetch_add(1, SeqCst);
        let lane = Self::wait_for_room(locks, ui, count, vms, waiting);
        if waiting.count.fetch_sub(1, SeqCst) == 1 {
            waiting.told.store(false, SeqCst);
        }
        lane
    }

    fn wait_for_room(
        locks: &Path,
        ui: &dyn Ui,
        count: usize,
        vms: fn() -> Result<Vec<Vec<u32>>>,
        waiting: &Waiting,
    ) -> Result<Self> {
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
            if first && let Some(lane) = Self::take(locks, count, &vms()?)? {
                return Ok(lane);
            }
            if round >= 5 && !waiting.told.swap(true, SeqCst) {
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

    fn take(locks: &Path, count: usize, vms: &[Vec<u32>]) -> Result<Option<Self>> {
        let mut held = Vec::new();
        let mut free = Vec::new();
        for number in 1..=LIMIT {
            let path = locks.join(format!("lane-{number}"));
            let lock = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)?;
            if lock.try_lock().is_ok() {
                free.push((lock, path));
            } else {
                let owner = fs::read_to_string(path)?.trim().parse().unwrap_or(0);
                // The VM of a script that is gone keeps the place busy, and counts by itself.
                if owner == 0 || Path::new(&format!("/proc/{owner}")).exists() {
                    held.push(owner);
                }
            }
        }
        if free.len() < count || taken(&held, vms) + count > LIMIT {
            return Ok(None);
        }
        let mut lanes = Vec::new();
        for (lock, path) in free.into_iter().take(count) {
            fs::write(path, std::process::id().to_string())?;
            lanes.push(lock);
        }
        Ok(Some(Self { _locks: lanes }))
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
    use super::*;
    use crate::ui::Recorder;

    struct Quiet;

    impl Ui for Quiet {
        fn emit(&self, _: &Event) {}
    }

    /// A program that another test starts right now holds a copy of a lock for a moment.
    fn soon<T>(take: impl Fn() -> Option<T>) -> Option<T> {
        (0..50).find_map(|_| {
            sleep(Duration::from_millis(20));
            take()
        })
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
        let take = || Lane::take(locks.path(), 1, &other).unwrap();
        let mut lanes: Vec<_> = (1..LIMIT).map(|_| soon(take).unwrap()).collect();
        assert!(take().is_none());
        lanes.pop();
        assert!(soon(take).is_some());
    }

    #[test]
    fn a_test_with_three_vms_needs_three_places() {
        let locks = tempfile::tempdir().unwrap();
        let take = |count, others| Lane::take(locks.path(), count, &vec![vec![1]; others]).unwrap();
        assert!(take(3, 2).is_none());
        let three = soon(|| take(3, 1)).unwrap();
        // Also while its VMs are off.
        assert!(take(1, 1).is_none());
        drop(three);
        assert!(soon(|| take(1, 1)).is_some());
    }

    #[test]
    fn a_vm_without_its_script_counts_once() {
        let locks = tempfile::tempdir().unwrap();
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        gone.wait().unwrap();
        let path = locks.path().join("lane-1");
        fs::write(&path, gone.id().to_string()).unwrap();
        let held = File::open(path).unwrap();
        held.lock().unwrap();
        let take = |others| Lane::take(locks.path(), 1, &vec![vec![1]; others]).unwrap();
        assert!(soon(|| take(3)).is_some());
        assert!(take(4).is_none());
    }

    #[test]
    fn the_first_in_line_keeps_its_turn() {
        let dir = tempfile::tempdir().unwrap();
        let locks = dir.path();
        let nobody = || Ok(Vec::new());
        let wait = move || Lane::wait_in(locks, &Quiet, 1, nobody, &Waiting::default()).unwrap();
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
    #[test]
    fn a_wait_is_shown_at_once_and_only_once() {
        #[derive(Default)]
        struct Shown(Mutex<Vec<String>>);
        impl Ui for Shown {
            fn emit(&self, event: &Event) {
                if let Event::Item { name, .. } = event {
                    self.0.lock().unwrap().push((*name).to_owned());
                }
            }
        }
        let locks = tempfile::tempdir().unwrap();
        let (shown, waiting) = (Shown::default(), Waiting::default());
        let nobody = || Ok(Vec::new());
        // As `prove` does it.
        let wait = || {
            let record = Recorder::beside(&shown);
            Lane::wait_in(locks.path(), &record, LIMIT, nobody, &waiting).unwrap()
        };
        let times = || shown.0.lock().unwrap().len();
        for round in 1..=2 {
            let taken = wait();
            thread::scope(|scope| {
                let tests = [(); 2].map(|()| scope.spawn(|| drop(wait())));
                sleep(Duration::from_millis(1600));
                let told = times();
                drop(taken);
                for test in tests {
                    test.join().unwrap();
                }
                assert_eq!(told, round);
            });
        }
        assert_eq!(times(), 2);
    }
}
