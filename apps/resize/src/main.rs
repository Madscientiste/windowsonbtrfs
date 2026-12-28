//! Grows or shrinks a btrfs volume, such as C:, and its partition, in the running Windows.

// The rules are tested on Linux too, where nothing calls them.
#![cfg_attr(not(windows), allow(dead_code))]

mod driver;
mod event;
#[cfg(windows)]
mod flow;
mod rules;
#[cfg(windows)]
mod windows;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use event::{Event, Reporter};

#[derive(Parser)]
#[command(about = "Grow or shrink a btrfs volume and its partition. Run it as administrator")]
struct Cli {
    /// Print one JSON object per line
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the sizes of the volume, of its partition and of the free space behind it. Changes nothing
    Show { drive: String },
    /// Grow the partition into the free space right behind it, then the file system
    Grow {
        drive: String,
        /// The new size, in bytes. Without it, the volume takes all the free space behind it
        #[arg(long, value_name = "BYTES")]
        size: Option<u64>,
    },
    /// Shrink the file system, wait until the driver has moved the data, then shrink the partition
    Shrink {
        drive: String,
        /// The new size, in bytes
        #[arg(long, value_name = "BYTES")]
        size: u64,
    },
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
        Command::Show { drive } => flow::show(drive, reporter),
        Command::Grow { drive, size } => flow::grow(drive, *size, reporter),
        Command::Shrink { drive, size } => flow::shrink(drive, *size, reporter),
    }
}

#[cfg(not(windows))]
fn run(_: &Command, _: &Reporter) -> anyhow::Result<()> {
    anyhow::bail!("this program only works in Windows")
}
