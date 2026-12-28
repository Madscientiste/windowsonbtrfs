//! Stops the script and everything it started. Ctrl+C alone is not enough: the VMs run in a process group
//! of their own, so they never hear it. `wob` itself goes on, to remove its temporary files.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use sysinfo::{Pid, ProcessesToUpdate, Signal, System};

/// The script that runs now, or 0.
static SCRIPT: AtomicU32 = AtomicU32::new(0);

static REQUESTED: AtomicBool = AtomicBool::new(false);

/// Whether the user asked to stop, so nothing new should start.
pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

/// Handles Ctrl+C, and a polite request to end from another program.
pub fn on_request() {
    ctrlc::set_handler(|| {
        REQUESTED.store(true, Ordering::SeqCst);
        match SCRIPT.load(Ordering::SeqCst) {
            0 => std::process::exit(130),
            script => stop_tree(Pid::from_u32(script)),
        }
    })
    .expect("nothing else handles Ctrl+C");
}

pub fn watch(script: u32) {
    SCRIPT.store(script, Ordering::SeqCst);
}

pub fn unwatch() {
    SCRIPT.store(0, Ordering::SeqCst);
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
