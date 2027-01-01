use std::{
    fs, io,
    path::Path,
    thread::{self, sleep},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use tempfile::TempDir;

use crate::{
    builds,
    cli::TryArgs,
    event::Event,
    lanes::Lane,
    port::{Port, cut_power},
    project::Project,
    runner::Script,
    shared::copy,
    silence,
    timeline::Answer,
    ui::Ui,
};

/// A script that never stops asking for one more start would take a place for ever.
const MOST_STARTS: u32 = 20;

pub fn run(project: &Project, ui: &dyn Ui, args: &TryArgs) -> Result<bool> {
    let script = match (&args.command, &args.file) {
        (Some(command), _) => command.clone(),
        (None, Some(file)) => {
            fs::read_to_string(file).with_context(|| format!("can't read {}", file.display()))?
        }
        (None, None) => unreachable!("clap asks for one of them"),
    };

    if let Some(out) = &args.out {
        ensure!(!out.exists(), "{} exists already", out.display());
    }

    let (name, _lock) = match args.mine {
        true => builds::mine(project, ui, &args.vm)?,
        false => {
            project.check_vm(&args.vm)?;
            (args.vm.clone(), builds::keep(project, &args.vm)?)
        }
    };

    // Everything the VM writes goes in these two, and disappears with them. Only the disk can be in
    // memory: Ubuntu does not let the virtual TPM open its socket there.
    let dir = scratch_in(&project.lab)?;
    let disk = disk_dir(project)?;
    let job = dir.path().join("job");
    fs::create_dir(&job)?;
    let guest = project.root.join("tools/lab/guest");
    fs::copy(guest.join("try.ps1"), job.join("run.ps1"))?;
    fs::copy(guest.join("words.ps1"), job.join("words.ps1"))?;
    // Windows PowerShell only reads UTF-8 when the file starts with this mark.
    fs::write(job.join("script.ps1"), format!("\u{feff}{script}"))?;
    for path in &args.with {
        let name = path
            .file_name()
            .context("--with needs a file or a folder with a name")?;
        let to = job.join(name);
        ensure!(!to.exists(), "wob try has a {} of its own", name.display());
        copy(path, &to)?;
    }

    let run = dir.path().join("run");
    let mut vm = Script::new(
        "try",
        project.root.join("tools/lab/vm.sh"),
        vec!["run".into(), name, job.to_string_lossy().into_owned()],
    );
    vm.env.push(("RUN_DIR", run.to_string_lossy().into_owned()));
    vm.env
        .push(("DISK_DIR", disk.path().to_string_lossy().into_owned()));
    // The words on the serial port say if the script ended.
    vm.env.push(("ASLEEP", "1".into()));
    vm.quiet = Some(silence::limit(0)?);
    let _lane = Lane::wait(project, ui, 1)?;
    let mut start = 1;
    let finished = loop {
        match one_start(project, ui, &vm, &run)? {
            (Answer::Unclear(_), _) => break false,
            (_, Some(Asked::OneMoreStart)) if start < MOST_STARTS => start += 1,
            (_, Some(Asked::OneMoreStart)) => {
                bail!("the script asked for more than {MOST_STARTS} starts")
            }
            (answer, Some(Asked::End)) => break answer == Answer::Passed,
            (Answer::Passed, None) => bail!("Windows stopped before the script ended"),
            (_, None) => break false,
        }
        vm.task = format!("try start {start}");
        vm.args = vec!["again".into(), run.to_string_lossy().into_owned()];
    };

    let out = run.join("out");
    let output = fs::read_to_string(out.join("output.txt")).unwrap_or_default();
    ui.emit(&Event::Result {
        text: output.trim(),
    });
    if let Some(folder) = &args.out {
        copy(&out, folder)?;
    }
    let failed = output.lines().any(|line| line.starts_with("FAIL "));
    Ok(finished && !failed && !out.join("error.txt").exists())
}

/// The last thing that the script told the host before the VM stopped.
enum Asked {
    OneMoreStart,
    End,
}

/// Returns how the run of the VM ended too.
fn one_start(
    project: &Project,
    ui: &dyn Ui,
    vm: &Script,
    run: &Path,
) -> Result<(Answer, Option<Asked>)> {
    // The words of the start before are in it.
    let _ = fs::remove_file(run.join("serial.log"));
    let mut port = Port::of(run);
    let mut asked = None;
    thread::scope(|scope| {
        let vm = scope.spawn(|| vm.run_in(project, ui));
        loop {
            let done = vm.is_finished();
            for line in port.lines()? {
                match line.trim().strip_prefix("WOB TRY ") {
                    Some("CUT-POWER") => {
                        cut_power(project, run)?;
                        asked = Some(Asked::OneMoreStart);
                    }
                    Some("HIBERNATE") => asked = Some(Asked::OneMoreStart),
                    Some("END") => asked = Some(Asked::End),
                    _ => {}
                }
            }
            if done {
                let vm = vm.join().expect("the thread of the VM does not panic")?;
                return Ok((vm.0, asked));
            }
            sleep(Duration::from_millis(50));
        }
    })
}

/// In memory when that exists: faster, and it spares the disk.
fn disk_dir(project: &Project) -> Result<TempDir> {
    let memory = Path::new("/dev/shm");
    let parent = if memory.is_dir() {
        memory
    } else {
        &project.lab
    };
    Ok(scratch_in(parent)?)
}

fn scratch_in(parent: &Path) -> io::Result<TempDir> {
    tempfile::Builder::new()
        .prefix("wob-try-")
        .tempdir_in(parent)
}
