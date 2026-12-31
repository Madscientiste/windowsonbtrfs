//! Finds new versions of Windows on btrfs. Only a release that the maintainer signed counts.

// The next change installs a version, and uses the rest.
#![allow(dead_code)]

#[cfg(windows)]
mod check;
#[cfg(windows)]
mod driver;
mod event;
mod key;
mod release;
#[cfg(windows)]
mod trust;
#[cfg(windows)]
mod web;

use std::{io::Write, process::ExitCode};

use clap::{Parser, Subcommand};

use event::Event;

#[derive(Parser)]
#[command(
    about = "Find new versions of Windows on btrfs. Run it as administrator. It answers in JSON"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// It always prints JSON. WoB Manager says this to each of our programs
    #[arg(long, global = true, hide = true)]
    json: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Show the newer versions. It asks GitHub at most once a day
    Check {
        /// Ask now
        #[arg(long)]
        now: bool,
    },
    /// Show or change whether it asks GitHub once a day
    Settings {
        #[arg(long, value_name = "on|off", value_parser = clap::builder::BoolishValueParser::new())]
        check: Option<bool>,
    },
}

fn main() -> ExitCode {
    #[cfg(windows)]
    if !check::libraries_from_system32() {
        return ExitCode::FAILURE;
    }
    let cli = Cli::parse();
    let (event, code) = match run(&cli.command) {
        Ok(event) => (event, ExitCode::SUCCESS),
        Err(error) => (
            Event::Error {
                message: format!("{error:#}"),
            },
            ExitCode::FAILURE,
        ),
    };
    say(&event);
    code
}

/// WoB Manager may be closed by now, and that must not stop an update halfway.
fn say(event: &Event) {
    let text = serde_json::to_string(event).expect("events are plain data");
    let _ = writeln!(std::io::stdout(), "{text}");
}

#[cfg(windows)]
fn run(command: &Command) -> anyhow::Result<Event> {
    match *command {
        Command::Check { now } => check::check(now),
        Command::Settings { check } => {
            if let Some(on) = check {
                check::turn(on)?;
            }
            check::state()
        }
    }
    .map(Event::Updates)
}

#[cfg(not(windows))]
fn run(_: &Command) -> anyhow::Result<Event> {
    anyhow::bail!("this program only works in Windows")
}
