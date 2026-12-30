# wob

One command for the whole project. The name is short for "Windows on btrfs".

```sh
cargo wob setup                 # check this computer
cargo wob build driver          # or bootloader, converter, installer
cargo wob test                  # list the tests
cargo wob test --layer quick    # the tests without a VM, in seconds
cargo wob test power-cut        # run one
cargo wob test power-cut -- 10  # with 10 power cuts
cargo wob try -c 'Get-Volume'   # run a line of PowerShell in a throwaway Windows
cargo wob vm list
```

**When 4 VMs run already:** a test waits for its turn, because more VMs at once make tests fail for no real reason. VMs that
were started without `wob` count too. The first in line gets the next free place. A test has one place, also when it starts
several of the small Linux VMs of `tools/lab/linux-vm.sh` at once, as `hard-cut` does: those extra ones do not count. `VNC=20` in front of a command gives its VM a screen number of 20 or higher.

**For scripts and agents:** add `--json` to get one JSON object per line. The exit code is 0 when it
worked, 1 when a check or a test failed, and 2 when the command could not run. Without a terminal, the
output is plain text.

## How it is built

- **`commands/`:** one file per command. They never print, they only send events.
- **`event.rs`:** everything a command can say. These names are the JSON format.
- **`ui/`:** three ways to show the events: `rich` for a person, `plain` for logs, `json` for programs.
- **`lanes.rs`:** the 4 places for VMs, shared by every `wob` on the computer.
- **`runner.rs`:** starts a script of the lab, and keeps its output in `.lab/logs/`.
- **`host/`:** what a computer needs, with one file per operating system.
- **`project.rs`:** finds the repository, its tests and its VMs.

The scripts do the real work, and they also run without `wob`.
