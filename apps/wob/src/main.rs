mod builds;
mod cli;
mod commands;
mod covers;
mod disk;
mod event;
mod host;
mod lanes;
mod port;
mod project;
mod runner;
mod shared;
mod silence;
mod source;
mod stop;
mod timeline;
mod ui;
mod verdict;

use std::{
    ffi::OsString,
    io::{IsTerminal, stdout},
    process::ExitCode,
};

use clap::Parser;

use cli::{Cli, Command, PrAction};
use event::Event;
use project::Project;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let asks_help = |word: &OsString| word == "-h" || word == "--help" || word == "help";
    if args.is_empty() || matches!(args.as_slice(), [word] if asks_help(word)) {
        ui::welcome::print(stdout().is_terminal());
        return ExitCode::SUCCESS;
    }

    let cli = Cli::parse();
    let ui = ui::choose(cli.json);
    stop::on_request();

    let result = Project::find().and_then(|project| match &cli.command {
        Command::Setup => commands::setup::run(&project, &*ui),
        Command::Status => commands::status::run(&project, &*ui),
        Command::Build { part } => commands::build::run(&project, &*ui, *part),
        Command::Test(args) => commands::test::run(&project, &*ui, args),
        Command::Prove(args) => commands::prove::run(&project, &*ui, args),
        Command::Try(args) => commands::try_script::run(&project, &*ui, args),
        Command::Pr {
            action: PrAction::Setup,
        } => commands::pr::setup(&project, &*ui),
        Command::Vm { action } => commands::vm::run(&project, &*ui, action),
    });

    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            ui.emit(&Event::Error {
                message: format!("{error:#}"),
            });
            // The same code clap uses for a wrong argument: the command itself could not run.
            ExitCode::from(2)
        }
    }
}
