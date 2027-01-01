//! Stops the script and everything it started. Ctrl+C alone is not enough: the VMs run in a process group
//! of their own, so they never hear it. `wob` itself goes on, to remove its temporary files.

use std::{
    collections::HashSet,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::sleep,
    time::{Duration, Instant},
};

use sysinfo::{
    Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, Signal, System, UpdateKind,
};

/// The scripts that run now.
static SCRIPTS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

static REQUESTED: AtomicBool = AtomicBool::new(false);

/// Whether the user asked to stop, so nothing new should start.
pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

/// Handles Ctrl+C, and a polite request to end from another program.
pub fn on_request() {
    ctrlc::set_handler(|| {
        REQUESTED.store(true, Ordering::SeqCst);
        let scripts = SCRIPTS.lock().unwrap().clone();
        if scripts.is_empty() {
            // A wait for a free place ends by itself, and removes its temporary files.
            sleep(Duration::from_secs(2));
            std::process::exit(130);
        }
        for script in scripts {
            stop_tree(script, None, Some(Signal::Term));
        }
    })
    .expect("nothing else handles Ctrl+C");
}

pub fn watch(script: u32) {
    SCRIPTS.lock().unwrap().push(script);
    // The request can come between the start of a script and this line.
    if requested() {
        stop_tree(script, None, Some(Signal::Term));
    }
}

pub fn unwatch(script: u32) {
    SCRIPTS.lock().unwrap().retain(|other| *other != script);
}

/// Ends a script that hangs, and everything that has its folder `run`. At first it only waits for `patience` seconds.
pub fn end(script: u32, run: &Path, patience: u64) {
    let (term, kill) = (Some(Signal::Term), Some(Signal::Kill));
    for (signal, seconds) in [(None, patience), (term, 20), (kill, 5)] {
        let start = Instant::now();
        // One signal: a second one would stop a script that cleans up.
        stop_tree(script, Some(run), signal);
        while start.elapsed().as_secs() < seconds && stop_tree(script, Some(run), None) {
            sleep(Duration::from_millis(200));
        }
    }
}

/// Returns whether something ran. Without a signal, it only looks.
fn stop_tree(script: u32, run: Option<&Path>, signal: Option<Signal>) -> bool {
    let Ok(mut system) = System::new() else {
        return false;
    };
    let what = ProcessRefreshKind::nothing().with_environ(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);

    let mut tree = vec![Pid::from_u32(script)];
    // A program in the background can have no parent any more, but it still has the RUN_DIR of its script.
    for (pid, process) in system.processes() {
        let words = process.environ().iter().filter_map(|word| word.to_str());
        let mut dirs = words.filter_map(|word| word.strip_prefix("RUN_DIR="));
        if run.is_some_and(|run| dirs.any(|dir| Path::new(dir).starts_with(run))) {
            tree.push(*pid);
        }
    }
    let mut next = 0;
    while next < tree.len() {
        let parent = tree[next];
        let children = system
            .processes()
            .values()
            .filter(|process| process.parent() == Some(parent));
        // Linux lists threads as processes too.
        tree.extend(
            children
                .filter(|child| child.thread_kind().is_none())
                .map(|child| child.pid()),
        );
        next += 1;
    }
    // Parents first, so that none of them starts its next step.
    let mut seen = HashSet::new();
    tree.retain(|pid| seen.insert(*pid));
    let mut ran = false;
    for process in tree.iter().filter_map(|pid| system.process(*pid)) {
        if process.status() == ProcessStatus::Zombie || process.thread_kind().is_some() {
            continue;
        }
        ran = true;
        if signal.is_some_and(|signal| process.kill_with(signal).is_none()) {
            process.kill();
        }
    }
    ran
}
