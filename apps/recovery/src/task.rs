//! The settings, and the scheduled task that takes the daily snapshots.

use std::{fs, os::windows::process::CommandExt, path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
};
use wob_disk::windows::wide;

use crate::event::Settings;

const TASK: &str = "Windows on btrfs daily snapshot";
const KEY: &str = r"SOFTWARE\WindowsOnBtrfs";
const KEEP: &str = "DailySnapshotsToKeep";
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

fn schtasks(args: &[&str]) -> Result<bool> {
    let output = Command::new(r"C:\Windows\System32\schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("start the task scheduler")?;
    Ok(output.status.success())
}

pub fn settings() -> Result<Settings> {
    let (mut keep, mut size) = (0u32, 4u32);
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(KEY).as_ptr(),
            wide(KEEP).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut keep).cast(),
            &mut size,
        )
    };
    Ok(Settings {
        daily: schtasks(&["/Query", "/TN", TASK])?,
        keep: if error == 0 && keep > 0 {
            keep
        } else {
            DEFAULT_KEEP
        },
    })
}

pub fn set_keep(keep: u32) -> Result<()> {
    let error = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            wide(KEY).as_ptr(),
            wide(KEEP).as_ptr(),
            REG_DWORD,
            (&raw const keep).cast(),
            4,
        )
    };
    ensure!(
        error == 0,
        "Windows did not save the setting (error {error}). Run this as administrator"
    );
    Ok(())
}

pub fn set_daily(on: bool) -> Result<()> {
    if !on {
        let gone =
            schtasks(&["/Delete", "/TN", TASK, "/F"])? || !schtasks(&["/Query", "/TN", TASK])?;
        ensure!(
            gone,
            "Windows did not remove the daily task. Run this as administrator"
        );
        return Ok(());
    }
    let program = std::env::current_exe()?;
    // The task runs with all rights. In another folder, any program could replace this one, and get them too.
    let safe = std::env::var_os("ProgramFiles").context("Windows has no Program Files folder")?;
    ensure!(
        program.starts_with(&safe),
        "daily snapshots need this program in {}. Move it there first",
        Path::new(&safe).display()
    );
    let xml = XML.replace(
        "PROGRAM",
        &program.display().to_string().replace('&', "&amp;"),
    );
    // Not in a Temp folder: there, another user could change the file before Windows reads it.
    let file = Path::new(r"C:\Windows\wob-daily-snapshot.xml");
    let utf16: Vec<u8> = format!("\u{feff}{xml}")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(file, utf16)?;
    let made = schtasks(&[
        "/Create",
        "/TN",
        TASK,
        "/XML",
        &file.display().to_string(),
        "/F",
    ]);
    let _ = fs::remove_file(file);
    ensure!(
        made?,
        "Windows did not accept the daily task. Run this as administrator"
    );
    Ok(())
}
