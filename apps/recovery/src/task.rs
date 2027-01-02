//! The settings, and the scheduled task that takes the daily snapshots.

use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::{
    Storage::FileSystem::READ_CONTROL,
    System::Registry::{
        HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
    },
};
use wob_disk::windows::wide;

use crate::{
    event::Settings,
    node::Node,
    rules::{self, Keep},
    windows::{SETTINGS, registry_text, show},
};

const TASK: &str = "Windows on btrfs daily snapshot";
const KEEP: &str = "DailySnapshotsToKeep";
/// The versions before these two had only daily ones. So where they are missing, none stays longer.
const WEEKLY: &str = "WeeklySnapshotsToKeep";
const MONTHLY: &str = "MonthlySnapshotsToKeep";
const DEFAULT_KEEP: u32 = 7;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// StartWhenAvailable: a computer that was off or asleep at midnight takes it later. The program itself makes sure
/// that there is only one each day.
const XML: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><CalendarTrigger>
    <StartBoundary>2026-01-01T00:00:00</StartBoundary>
    <ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>
  </CalendarTrigger></Triggers>
  <Principals><Principal id="System"><UserId>S-1-5-18</UserId></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT4H</ExecutionTimeLimit>
  </Settings>
  <Actions Context="System"><Exec><Command>PROGRAM</Command><Arguments>daily</Arguments></Exec></Actions>
</Task>
"#;

/// Gives back what it says, or nothing when it fails.
fn schtasks(args: &[&str]) -> Result<Option<String>> {
    let output = Command::new(r"C:\Windows\System32\schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        // It asks before it replaces a task. This answers no.
        .stdin(Stdio::null())
        .output()
        .context("start the task scheduler")?;
    let said = || String::from_utf8_lossy(&output.stdout).into_owned();
    Ok(output.status.success().then(said))
}

/// A normal user can make a task with our name too.
fn is_on() -> Result<bool> {
    let program = std::env::current_exe()?.canonicalize()?;
    let task = schtasks(&["/Query", "/TN", TASK, "/XML"])?;
    Ok(task.is_some_and(|task| rules::is_our_task(&task, &show(&program))))
}

fn read(name: &str) -> Option<u32> {
    let (mut number, mut size) = (0u32, 4u32);
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(SETTINGS).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut number).cast(),
            &mut size,
        )
    };
    (error == 0).then_some(number)
}

pub fn settings() -> Result<Settings> {
    Ok(Settings {
        daily: is_on()?,
        keep: Keep {
            daily: read(KEEP).filter(|n| *n > 0).unwrap_or(DEFAULT_KEEP),
            weekly: read(WEEKLY).unwrap_or(0),
            monthly: read(MONTHLY).unwrap_or(0),
        },
    })
}

/// Somebody chose a number before.
pub fn was_set() -> bool {
    [KEEP, WEEKLY, MONTHLY]
        .into_iter()
        .any(|name| read(name).is_some())
}

/// The number of daily, weekly and monthly ones. Nothing leaves it as it is.
pub fn set_keep(numbers: [Option<u32>; 3]) -> Result<()> {
    for (name, number) in [KEEP, WEEKLY, MONTHLY].into_iter().zip(numbers) {
        if let Some(number) = number {
            write(name, number)?;
        }
    }
    Ok(())
}

fn write(name: &str, number: u32) -> Result<()> {
    let error = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            wide(SETTINGS).as_ptr(),
            wide(name).as_ptr(),
            REG_DWORD,
            (&raw const number).cast(),
            4,
        )
    };
    ensure!(
        error == 0,
        "Windows did not save the setting (error {error}). Run this as administrator"
    );
    Ok(())
}

/// The path of this program. The task runs with all rights, so nobody else may be able to put another program there.
fn safe_program() -> Result<PathBuf> {
    let program = std::env::current_exe()?.canonicalize()?;
    let key = r"SOFTWARE\Microsoft\Windows\CurrentVersion";
    let safe = registry_text(key, "ProgramFilesDir").context("Windows has no Program Files")?;
    let small = |path: &Path| PathBuf::from(show(path).to_lowercase());
    let end = small(&Path::new(&safe).canonicalize()?);
    ensure!(
        small(&program).starts_with(&end),
        "daily snapshots need this program in {safe}. Copy it there first"
    );
    for at in program.ancestors() {
        let open = Node::open(at, READ_CONTROL)
            .and_then(|node| node.rights())
            .with_context(|| format!("read who can change {}", show(at)))?
            .others_can_change();
        ensure!(
            !open,
            "other users can change {}. Make a new folder in {safe} as administrator, and copy this program there. Don't move it: then it keeps its old rights",
            show(at)
        );
        if small(at) == end {
            break;
        }
    }
    Ok(program)
}

pub fn set_daily(on: bool) -> Result<()> {
    let program = if on { Some(safe_program()?) } else { None };
    // Also before a new one: who made the old one could still change it.
    let gone = schtasks(&["/Delete", "/TN", TASK, "/F"])?.is_some()
        || schtasks(&["/Query", "/TN", TASK])?.is_none();
    ensure!(
        gone,
        "Windows did not remove the daily task. Run this as administrator"
    );
    let Some(program) = program else {
        return Ok(());
    };
    let xml = XML.replace("PROGRAM", &show(&program).replace('&', "&amp;"));
    // Not in a Temp folder: there, another user could change the file before Windows reads it.
    let file = Path::new(r"C:\Windows\wob-daily-snapshot.xml");
    let utf16: Vec<u8> = format!("\u{feff}{xml}")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(file, utf16)?;
    let made = schtasks(&["/Create", "/TN", TASK, "/XML", &file.display().to_string()]);
    let _ = fs::remove_file(file);
    ensure!(
        made?.is_some() && is_on()?,
        "Windows did not accept the daily task. Run this as administrator"
    );
    Ok(())
}
