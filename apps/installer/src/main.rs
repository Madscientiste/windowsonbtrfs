//! Installs Windows on btrfs. It runs in WinPE, the small Windows on the USB stick.

// The rules are tested on Linux too, where nothing calls them.
#![cfg_attr(not(windows), allow(dead_code))]

mod content;
mod event;
mod firmware;
#[cfg(windows)]
mod install;
mod plan;
mod progress;
#[cfg(windows)]
mod windows;

use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use event::{Event, Reporter};

#[derive(Parser)]
#[command(about = "Install Windows on btrfs")]
struct Cli {
    /// Print one JSON object per line
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List the disks, their partitions and their free space. Changes nothing
    Disks,
    /// Install Windows. Other partitions stay as they are, unless you ask to erase the disk
    Install(Install),
    /// Put back the partition table that an installation saved on the stick. What was in the partitions does not change
    RestorePartitions(Restore),
}

#[derive(Args)]
struct Restore {
    /// The number of the disk, from "disks"
    #[arg(long)]
    disk: u32,
    /// The copy, such as D:\wob\partition-table-disk0-1.gpt
    #[arg(long)]
    file: std::path::PathBuf,
    /// Also when partitions would be lost, or when the disk has another table or none, as after an installation that
    /// erased it
    #[arg(long)]
    replace: bool,
}

#[derive(Args)]
struct Install {
    /// The number of the disk, from "disks"
    #[arg(long)]
    disk: u32,
    /// Use the free space that starts at this byte, from "disks"
    #[arg(long, value_name = "START", required_unless_present = "erase_disk")]
    free_space: Option<u64>,
    /// Erase the whole disk first
    #[arg(long, conflicts_with = "free_space")]
    erase_disk: bool,
    /// Use only this many bytes for the new partitions, and leave the rest free
    #[arg(long, value_name = "BYTES")]
    size: Option<u64>,
    /// Which Windows of the install file, such as 1
    #[arg(long, default_value_t = 1)]
    image: u32,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let reporter = Reporter { json: cli.json };
    match run(&cli.command, &reporter) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            reporter.say(&Event::Error {
                message: format!("{error:#}"),
            });
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn run(command: &Command, reporter: &Reporter) -> anyhow::Result<()> {
    match command {
        Command::Disks => {
            for disk in windows::disks()? {
                let free = disk.free();
                reporter.say(&Event::Disk { disk: &disk, free });
            }
            Ok(())
        }
        Command::Install(options) => install::run(options, reporter),
        Command::RestorePartitions(options) => {
            let before = wob_disk::windows::restore_table(options.disk, &options.file, options.replace)?;
            reporter.say(&Event::Restored { before });
            Ok(())
        }
    }
}

#[cfg(not(windows))]
fn run(_: &Command, _: &Reporter) -> anyhow::Result<()> {
    anyhow::bail!("this program only works in Windows")
}
