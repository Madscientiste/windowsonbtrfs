//! Takes, lists, keeps and deletes the snapshots of C:, in the running Windows.

// The rules are tested on Linux too, where nothing calls them.
#![cfg_attr(not(windows), allow(dead_code))]

mod event;
#[cfg(windows)]
mod flow;
#[cfg(windows)]
mod list;
#[cfg(windows)]
mod node;
mod once;
#[cfg(windows)]
mod remove;
#[cfg(windows)]
mod restart;
mod rights;
mod rules;
#[cfg(windows)]
mod task;
#[cfg(windows)]
mod windows;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use event::{Event, Reporter};

#[derive(Parser)]
#[command(about = "Take and manage snapshots of C:. Run it as administrator")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Take a snapshot with this label, as "take" does
    label: Option<String>,
    /// Take one with this whole name, for tests
    #[arg(
        short = 'n',
        value_name = "NAME",
        hide = true,
        conflicts_with = "label"
    )]
    name: Option<String>,
    /// The old way to write "keep"
    #[arg(long, hide = true)]
    keep: bool,
    /// Print one JSON object per line
    #[arg(long, global = true)]
    json: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Show the snapshots, and which Windows runs now
    List,
    /// Take a snapshot
    Take { label: Option<String> },
    /// Delete a snapshot, by its number or its name in the list
    Delete { snapshot: String },
    /// Give a daily snapshot a name. The daily run then never deletes it
    Name {
        /// The number or the name in the list
        snapshot: String,
        label: String,
    },
    /// Make the Windows that runs now the one that starts by default
    Keep,
    /// Restart the PC, and start a snapshot once. The start after it is a normal one
    Start {
        /// The number or the name in the list
        snapshot: String,
        /// How many seconds the restart may take, for tests
        #[arg(long, hide = true, default_value_t = 300)]
        wait: u64,
    },
    /// Take the snapshot of today, and delete the daily ones that are too old. The scheduled task runs this
    Daily,
    /// Show or change the settings
    Settings {
        /// Take one snapshot each day
        #[arg(long, value_name = "on|off", value_parser = clap::builder::BoolishValueParser::new())]
        daily: Option<bool>,
        /// How many of the daily ones stay
        #[arg(long, value_name = "NUMBER", value_parser = clap::value_parser!(u32).range(1..=99))]
        keep: Option<u32>,
        /// Of how many weeks before those the newest one stays
        #[arg(long, value_name = "NUMBER", value_parser = clap::value_parser!(u32).range(0..=52))]
        weekly: Option<u32>,
        /// Of how many months before those the newest one stays
        #[arg(long, value_name = "NUMBER", value_parser = clap::value_parser!(u32).range(0..=24))]
        monthly: Option<u32>,
        /// For the setup: where nobody chose a number yet, 4 weekly ones stay too
        #[arg(long, hide = true)]
        new: bool,
    },
}

fn main() -> ExitCode {
    #[cfg(windows)]
    if !windows::libraries_from_system32() {
        return ExitCode::FAILURE;
    }
    let cli = Cli::parse();
    let reporter = Reporter { json: cli.json };
    match run(cli, &reporter) {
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
fn run(cli: Cli, reporter: &Reporter) -> anyhow::Result<()> {
    flow::forget_choice();
    match cli.command {
        None if cli.keep => flow::keep(reporter),
        None => flow::take(cli.label, cli.name, reporter),
        Some(Command::Take { label }) => flow::take(label, None, reporter),
        Some(Command::List) => flow::list(reporter),
        Some(Command::Delete { snapshot }) => flow::delete(&snapshot, reporter),
        Some(Command::Name { snapshot, label }) => flow::name(&snapshot, &label, reporter),
        Some(Command::Keep) => flow::keep(reporter),
        Some(Command::Start { snapshot, wait }) => flow::start(&snapshot, wait, reporter),
        Some(Command::Daily) => flow::daily(reporter),
        Some(Command::Settings {
            daily,
            keep,
            weekly,
            monthly,
            new,
        }) => {
            let weekly = weekly.or((new && !task::was_set()).then_some(4));
            flow::settings(daily, [keep, weekly, monthly], reporter)
        }
    }
}

#[cfg(not(windows))]
fn run(_: Cli, _: &Reporter) -> anyhow::Result<()> {
    anyhow::bail!("this program only works in Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_commands_still_work() {
        let read = |args: &str| Cli::try_parse_from(args.split(' ')).unwrap();
        assert_eq!(read("snapshot Before").label.as_deref(), Some("Before"));
        assert_eq!(read("snapshot -n Whole").name.as_deref(), Some("Whole"));
        assert!(read("snapshot --keep").keep);
        for args in ["snapshot --json take Before", "snapshot take Before --json"] {
            let cli = read(args);
            assert!(cli.json && cli.label.is_none());
            assert!(matches!(cli.command, Some(Command::Take { label: Some(l) }) if l == "Before"));
        }
    }
}
