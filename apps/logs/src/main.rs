use std::{
    fs::File,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
use clap::Parser;
use jiff::tz::TimeZone;
use wob_logs::{
    gather::{self, Gathered},
    report,
    text::Screen,
};

/// Says how the last start of Windows went, then shows the details.
///
/// It only reads. Nothing is sent, and the report has no names, addresses, keys or paths of your files.
#[derive(Parser)]
#[command(name = "wob-logs", version, after_help = HELP)]
struct Args {
    /// Show one start: 0 is the last one, 1 the one before
    #[arg(long, value_name = "N", conflicts_with = "list")]
    start: Option<usize>,
    /// List all the starts, the newest first
    #[arg(long)]
    list: bool,
    /// Print the report as one line of JSON, for programs
    #[arg(long)]
    json: bool,
    /// In Linux: the folder where the drive of Windows is mounted
    #[arg(long, value_name = "PATH")]
    windows: Option<PathBuf>,
    /// The log of our boot loader, when it is not found by itself
    #[arg(long, value_name = "FILE")]
    boot_log: Option<PathBuf>,
    /// Also write the report to a new file, in words
    #[arg(long, value_name = "FILE")]
    save: Option<PathBuf>,
}

const HELP: &str = "\
In Windows, its own tool wevtutil first copies the logs to a temporary folder. These copies are deleted at the end,
also after an error.

When Windows does not start, read its logs from Linux. Mount its drive without a single write first:
  sudo mount -o ro,rescue=nologreplay /dev/nvme0n1p3 /mnt
  sudo wob-logs --windows /mnt
Replace /dev/nvme0n1p3 with the partition of Windows. \"lsblk -f\" shows it. After a power loss, the last seconds
can be missing: they are in the part that this way of mounting leaves alone.";

fn main() -> ExitCode {
    match run(&Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &Args) -> Result<()> {
    let logs = gather(args)?;
    let count = logs.starts.len();
    ensure!(
        args.start.is_none_or(|n| n < count),
        "The logs have {count} starts, numbered from 0. See them with --list."
    );
    let report = report::report(
        &logs.starts,
        logs.missing,
        args.start,
        &TimeZone::system(),
        &logs.private,
    );
    let words = |screen: Screen| {
        if args.list {
            screen.list(&report)
        } else {
            screen.one(&report)
        }
    };
    let plain = Screen {
        width: 96,
        color: false,
    };
    let terminal = console::Term::stdout();
    let screen = Screen {
        width: terminal.size().1.into(),
        color: console::colors_enabled(),
    };
    let text = if args.json {
        serde_json::to_string(&report)? + "\n"
    } else {
        words(if terminal.is_term() { screen } else { plain })
    };
    if let Some(path) = &args.save {
        let mut file = File::create_new(path)
            .with_context(|| format!("can't make the new file {}", path.display()))?;
        file.write_all(words(plain).as_bytes())?;
    }
    match io::stdout().write_all(text.as_bytes()) {
        // The reader of a pipe, such as "head", may stop early.
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}

fn gather(args: &Args) -> Result<Gathered> {
    #[cfg(windows)]
    if args.windows.is_none() {
        return wob_logs::live::read(args.boot_log.as_deref());
    }
    gather::from_folder(args.windows.as_deref(), args.boot_log.as_deref())
}
