//! Stops the script and everything it started. Ctrl+C alone is not enough: the VMs run in a process group
//! of their own, so they never hear it. `wob` itself goes on, to remove its temporary files.

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::sleep,
    time::Duration,
};

use sysinfo::{Pid, ProcessesToUpdate, Signal, System};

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
            stop_tree(Pid::from_u32(script));
        }
    })
    .expect("nothing else handles Ctrl+C");
}

pub fn watch(script: u32) {
    SCRIPTS.lock().unwrap().push(script);
    // The request can come between the start of a script and this line.
    if requested() {
        stop_tree(Pid::from_u32(script));
    }
}

pub fn unwatch(script: u32) {
    SCRIPTS.lock().unwrap().retain(|other| *other != script);
}

fn stop_tree(script: Pid) {
    let Ok(mut system) = System::new() else {
        return;
    };
    system.refresh_processes(ProcessesToUpdate::All, true);

    let mut tree = vec![script];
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
    for process in tree.iter().filter_map(|pid| system.process(*pid)) {
        if process.kill_with(Signal::Term).is_none() {
            process.kill();
        }
    }
}
