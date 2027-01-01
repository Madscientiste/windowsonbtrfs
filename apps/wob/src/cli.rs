use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::{
    lanes::LIMIT,
    project::{DEFAULT_VM, Layer},
};

/// Set up, build and test Windows on btrfs.
#[derive(Parser)]
#[command(
    version,
    arg_required_else_help = true,
    after_help = "Exit codes: 0 it worked, 1 a check or a test failed, 2 the command could not run.\n\
                  Scripts and agents: add --json to get one JSON object per line."
)]
pub struct Cli {
    /// Print one JSON object per line, for scripts and agents
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Check that this computer can build and test the project
    Setup,
    /// Show running VMs, lab space, builds, and the last 10 runs
    Status,
    /// Build one part of the project
    Build { part: Part },
    /// Run a test, or list them all when no name is given
    Test(TestArgs),
    /// Show that a test fails on the old driver and passes on yours
    Prove(ProveArgs),
    /// Run a PowerShell script in a throwaway Windows, and show what it prints
    Try(TryArgs),
    /// Get your branch ready for a pull request
    Pr {
        #[command(subcommand)]
        action: PrAction,
    },
    /// Work with the test VMs
    Vm {
        #[command(subcommand)]
        action: VmAction,
    },
}

#[derive(Subcommand)]
pub enum PrAction {
    /// Merge the newest dev into it, check it, run the tests of its changes, and write what was tested. It never pushes
    Setup,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Part {
    /// The btrfs driver for Windows
    Driver,
    /// The boot loader and its menu
    Bootloader,
    /// The tool that turns an NTFS disk into btrfs
    Converter,
    /// The USB stick that installs Windows on btrfs
    Installer,
    /// The setup file of WoB Manager, for a Windows that is already on btrfs
    Manager,
}

#[derive(Args, Clone)]
pub struct TestArgs {
    /// Names of the tests
    pub names: Vec<String>,
    /// Run all the tests of a layer, or of more, such as quick,features. The quickest layer goes first
    #[arg(long, value_delimiter = ',', conflicts_with_all = ["names", "extra"])]
    pub layer: Vec<Layer>,
    /// Run the tests that your changes since dev can break, on your own driver as --mine does. With
    /// --layer, only those of that layer
    #[arg(long, conflicts_with_all = ["names", "extra"])]
    pub changed: bool,
    /// Only show what --changed would run, and why
    #[arg(long, requires = "changed")]
    pub dry_run: bool,
    /// Go on with the next layer after a failure
    #[arg(long, conflicts_with = "names")]
    pub keep_going: bool,
    /// VM to run it in
    #[arg(long, default_value = DEFAULT_VM)]
    pub vm: String,
    /// Build the driver and the boot loader from your files, and run it on a copy of the VM with both
    #[arg(long)]
    pub mine: bool,
    /// How many tests may run at once: 3 for the quick layer, else 1. It always waits when the
    /// whole computer runs 4 VMs
    #[arg(long)]
    pub jobs: Option<usize>,
    /// Don't run a test a second time when it ended without a result
    #[arg(long)]
    pub once: bool,
    /// Run the tests that can share a Windows in one, one after the other
    #[arg(long)]
    pub together: bool,
    /// More arguments for the test itself
    #[arg(last = true)]
    pub extra: Vec<String>,
}

#[derive(Args)]
pub struct ProveArgs {
    /// Names of the tests
    #[arg(required = true)]
    pub names: Vec<String>,
    /// Run them on Windows on NTFS too, where they must pass
    #[arg(long)]
    pub ntfs: bool,
    /// Commit with the old driver [default: where your branch left dev]
    #[arg(long, value_name = "COMMIT")]
    pub before: Option<String>,
    /// Run each test this many times on each side, for a bug that comes at random. One run is
    /// weak proof there
    #[arg(long, default_value_t = 1, value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..=20))]
    pub times: usize,
    /// How many VMs may run at once. It always waits when the whole computer runs 4
    #[arg(long, default_value_t = LIMIT)]
    pub jobs: usize,
    /// Run the tests that can share a Windows in one for each driver
    #[arg(long, conflicts_with = "extra")]
    pub together: bool,
    /// VM on btrfs that gets both drivers
    #[arg(long, default_value = DEFAULT_VM)]
    pub vm: String,
    /// More arguments for the tests
    #[arg(last = true)]
    pub extra: Vec<String>,
}

#[derive(Args)]
pub struct TryArgs {
    /// PowerShell file to run
    #[arg(required_unless_present = "command")]
    pub file: Option<PathBuf>,
    /// Run this text instead of a file
    #[arg(short, long, conflicts_with = "file")]
    pub command: Option<String>,
    /// VM to copy
    #[arg(long, default_value = DEFAULT_VM)]
    pub vm: String,
    /// Build the driver and the boot loader from your files, and use a VM with both
    #[arg(long)]
    pub mine: bool,
    /// A file or folder for the script. It finds it in $PSScriptRoot
    #[arg(long, value_name = "PATH")]
    pub with: Vec<PathBuf>,
    /// Keep what the script writes in $Out. The folder must not exist yet
    #[arg(long, value_name = "FOLDER")]
    pub out: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum VmAction {
    /// List the test VMs
    List,
}

/// Builds a copy-pasteable `tools/wob` command with optional env vars and shell quoting.
pub fn rerun(sub: &[&str], extra: &[String], include_build: bool) -> String {
    let vars: &[&str] = if include_build {
        &["BUILD", "SECURE_BOOT", "VENTOY"]
    } else {
        &["SECURE_BOOT", "VENTOY"]
    };
    let env: Vec<(&str, String)> = vars
        .iter()
        .filter_map(|&k| {
            let v = std::env::var(k).ok()?;
            (!v.is_empty()).then_some((k, v))
        })
        .collect();
    let refs: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    rerun_with_env(sub, extra, &refs)
}

/// Builds the rerun command for one test inside `wob prove`, keeping all flags.
pub fn rerun_prove(name: &str, args: &ProveArgs) -> String {
    let times = args.times.to_string();
    let mut sub: Vec<&str> = vec!["prove", name];
    if args.ntfs {
        sub.push("--ntfs");
    }
    if let Some(commit) = &args.before {
        sub.extend(["--before", commit.as_str()]);
    }
    if args.times != 1 {
        sub.extend(["--times", times.as_str()]);
    }
    if args.vm != DEFAULT_VM {
        sub.extend(["--vm", args.vm.as_str()]);
    }
    rerun(&sub, &args.extra, false)
}

fn rerun_with_env(sub: &[&str], extra: &[String], env: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (k, v) in env {
        out.push_str(&format!("{k}={} ", shell_quote(v)));
    }
    out.push_str("tools/wob");
    for arg in sub {
        out.push(' ');
        out.push_str(&shell_quote(arg));
    }
    if !extra.is_empty() {
        out.push_str(" --");
        for arg in extra {
            out.push(' ');
            out.push_str(&shell_quote(arg));
        }
    }
    out
}

fn shell_quote(arg: &str) -> String {
    let safe = !arg.is_empty()
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/:=@+-".contains(&b));
    if safe {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    #[test]
    fn arguments_are_consistent() {
        super::Cli::command().debug_assert();
    }

    #[test]
    fn rerun_keeps_build_quotes_and_cargo_wob() {
        assert_eq!(
            super::rerun_with_env(
                &["build", "installer"],
                &[],
                &[("BUILD", "mine"), ("SECURE_BOOT", "1"), ("VENTOY", "1")]
            ),
            "BUILD=mine SECURE_BOOT=1 VENTOY=1 tools/wob build installer"
        );
        let extra = vec!["two words".into(), "$(x)".into(), "it's".into()];
        assert_eq!(
            super::rerun_with_env(&["test", "bad"], &extra, &[]),
            "tools/wob test bad -- 'two words' '$(x)' 'it'\\''s'"
        );
        let args = super::ProveArgs {
            names: vec!["fix".into()],
            ntfs: true,
            before: Some("HEAD~2".into()),
            times: 3,
            jobs: 4,
            together: false,
            vm: "win11-alt".into(),
            extra: vec!["10".into(), "two words".into()],
        };
        assert_eq!(
            super::rerun_prove("fix", &args),
            "tools/wob prove fix --ntfs --before 'HEAD~2' --times 3 --vm win11-alt -- 10 'two words'"
        );
    }
}
