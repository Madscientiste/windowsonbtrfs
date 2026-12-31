use std::{fs, io, path::Path};

use anyhow::{Context, Result};
use tempfile::TempDir;

use crate::{
    builds, cli::TryArgs, event::Event, lanes::Lane, project::Project, runner::Script, ui::Ui,
};

/// Keeps what the script prints, and still fails when the script fails.
const WRAPPER: &str = r#"param([string]$Out)
$ErrorActionPreference = 'Stop'
$file = "$Out\output.txt"
try { & "$PSScriptRoot\script.ps1" *>&1 | Out-String -Width 160 -Stream | Out-File -Encoding utf8 $file }
catch { "error: $_" | Out-File -Append -Encoding utf8 $file; throw }
"#;

pub fn run(project: &Project, ui: &dyn Ui, args: &TryArgs) -> Result<bool> {
    let script = match (&args.command, &args.file) {
        (Some(command), _) => command.clone(),
        (None, Some(file)) => {
            fs::read_to_string(file).with_context(|| format!("can't read {}", file.display()))?
        }
        (None, None) => unreachable!("clap asks for one of them"),
    };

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
    fs::write(job.join("run.ps1"), WRAPPER)?;
    // Windows PowerShell only reads UTF-8 when the file starts with this mark.
    fs::write(job.join("script.ps1"), format!("\u{feff}{script}"))?;

    let run = dir.path().join("run");
    let mut vm = Script::new(
        "try",
        project.root.join("tools/lab/vm.sh"),
        vec!["run".into(), name, job.to_string_lossy().into_owned()],
    );
    vm.env.push(("RUN_DIR", run.to_string_lossy().into_owned()));
    vm.env
        .push(("DISK_DIR", disk.path().to_string_lossy().into_owned()));
    let _lane = Lane::wait(project, ui, 1)?;
    let finished = vm.run(project, ui)?;

    let out = run.join("out");
    if let Ok(output) = fs::read_to_string(out.join("output.txt")) {
        ui.emit(&Event::Result {
            text: output.trim_start_matches('\u{feff}').trim(),
        });
    }
    Ok(finished && !out.join("error.txt").exists())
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
