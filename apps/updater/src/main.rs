//! Finds and installs new versions of Windows on btrfs. Only a release that the maintainer signed counts.

// The rules are tested on Linux too, where nothing calls them.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod check;
#[cfg(windows)]
mod driver;
mod event;
mod firmware;
#[cfg(windows)]
mod folder;
#[cfg(windows)]
mod hypervisor;
#[cfg(windows)]
mod install;
mod key;
#[cfg(windows)]
mod loader;
mod release;
#[cfg(windows)]
mod share;
#[cfg(windows)]
mod store;
#[cfg(windows)]
mod trust;
#[cfg(windows)]
mod web;

use std::{io::Write, path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};

use event::Event;
use release::Version;

#[derive(Parser)]
#[command(
    about = "Find and install new versions of Windows on btrfs. Run it as administrator. It answers in JSON"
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
    /// Take a snapshot, and install a version that the last check found
    Install { version: Version },
    /// Take the Secure Boot key of this PC into Windows, so that it can sign a new boot loader
    ImportKey {
        /// With db.key and db.pem in it. Without one, it looks on all disks
        folder: Option<PathBuf>,
        /// When it finds none, let the user choose the folder
        #[arg(long)]
        ask: bool,
    },
    /// Let Windows start its hypervisor with Secure Boot on. Docker, WSL 2 and memory integrity need it
    Hypervisor {
        #[arg(value_name = "on|off", action = clap::ArgAction::Set, value_parser = clap::builder::BoolishValueParser::new())]
        on: bool,
        /// With PK.key and PK.pem in it, to turn it on. Without one, it looks on all disks
        folder: Option<PathBuf>,
    },
    /// Let Windows write to a btrfs drive that Linux shares, or only read it again
    Share {
        #[arg(value_name = "on|off", action = clap::ArgAction::Set, value_parser = clap::builder::BoolishValueParser::new())]
        on: bool,
        uuid: String,
    },
    /// Repair the Store apps that an older driver left damaged
    RepairStoreApps,
    /// Restart the PC, which starts an installed version
    Restart,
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
    // Without it, the notes of the boot loader can't be read, and an old version would look new.
    wob_disk::windows::enable_privilege("SeSystemEnvironmentPrivilege", "look at this PC")?;
    match command {
        Command::Check { now } => {
            // WoB Manager starts with a check, and "Check again" doesn't have to count them once more.
            if !now && let Ok(apps) = store::look() {
                say(&apps);
            }
            // Without them everything else works, and the next check tries again.
            check::check(*now).inspect(|found| {
                if *now || found.on {
                    drop(check::add_later_programs());
                }
            })
        }
        Command::Install { version } => return install::install(*version),
        Command::RepairStoreApps => return store::repair(),
        Command::Restart => return install::restart(),
        Command::ImportKey { folder, ask } => {
            let found = loader::import_key(folder.as_deref());
            let chosen = if *ask && found.is_err() {
                folder::choose()
            } else {
                None
            };
            chosen
                .map_or(found, |folder| loader::import_key(Some(&folder)))
                .and_then(|()| check::state())
        }
        Command::Hypervisor { on, folder } => if *on {
            hypervisor::on(folder.as_deref())
        } else {
            hypervisor::off()
        }
        .and_then(|()| check::state()),
        Command::Share { on, uuid } => if *on {
            share::on(uuid)
        } else {
            share::off(uuid)
        }
        .and_then(|()| check::state()),
        Command::Settings { check } => {
            if let Some(on) = check {
                check::turn(*on)?;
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
