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
    /// Build one part of the project
    Build { part: Part },
    /// Run a test, or list them all when no name is given
    Test(TestArgs),
    /// Show that a test fails on the old driver and passes on yours
    Prove(ProveArgs),
    /// Repeat a failed run of `test --together`, and find the smallest group of tests that still fails
    Replay(ReplayArgs),
    /// Run a PowerShell script in a throwaway Windows, and show what it prints
    Try(TryArgs),
    /// Work with the test VMs
    Vm {
        #[command(subcommand)]
        action: VmAction,
    },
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
}

#[derive(Args)]
pub struct TestArgs {
    /// Names of the tests
    pub names: Vec<String>,
    /// Run all the tests of a layer, or of more, such as quick,features. The quickest layer goes first
    #[arg(long, value_delimiter = ',', conflicts_with_all = ["names", "extra"])]
    pub layer: Vec<Layer>,
    /// Go on with the next layer after a failure
    #[arg(long, requires = "layer")]
    pub keep_going: bool,
    /// VM to run it in
    #[arg(long, default_value = DEFAULT_VM)]
    pub vm: String,
    /// Build the driver and the boot loader from your files, and run it on a copy of the VM with both
    #[arg(long)]
    pub mine: bool,
    /// How many tests may run at once. It always waits when the whole computer runs 4 VMs
    #[arg(long, default_value_t = 1)]
    pub jobs: usize,
    /// Don't run a failed test a second time
    #[arg(long)]
    pub once: bool,
    /// Run the tests that can share a Windows in one, one after the other
    #[arg(long)]
    pub together: bool,
    /// Number behind the random choices of the tests, to make the same ones again
    #[arg(long)]
    pub seed: Option<u32>,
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
    /// Commit with the old driver [default: where your branch left origin/main]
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
pub struct ReplayArgs {
    /// Name of the run in `.lab/runs`, or a part of it
    pub run: String,
    /// How often each try runs, because two runs never have the same timing
    #[arg(long, default_value_t = 2, value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..=20))]
    pub times: usize,
    /// Another VM than the one of the run
    #[arg(long)]
    pub vm: Option<String>,
    /// Build the driver and the boot loader from your files, and put them in a VM on top of `--vm`
    #[arg(long, requires = "vm")]
    pub mine: bool,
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
}

#[derive(Subcommand)]
pub enum VmAction {
    /// List the test VMs
    List,
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    #[test]
    fn arguments_are_consistent() {
        super::Cli::command().debug_assert();
    }
}
