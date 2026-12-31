mod builds;
mod cli;
mod commands;
mod covers;
mod disk;
mod event;
mod host;
mod lanes;
mod project;
mod runner;
mod shared;
mod source;
mod stop;
mod timeline;
mod ui;
mod verdict;

use std::{
    io::{IsTerminal, stdout},
    process::ExitCode,
};

use clap::Parser;

use cli::{Cli, Command};
use event::Event;
use project::Project;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty()
        || matches!(
            args.as_slice(),
            [flag] if matches!(flag.as_str(), "-h" | "--help" | "help")
        )
    {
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
