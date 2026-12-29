# Rules for agents

Read [README.md](README.md) first, then [docs/status.md](docs/status.md) and [tests/README.md](tests/README.md).
Then read [CONTRIBUTING.md](CONTRIBUTING.md). It lists the AI models that may write a pull request. If yours is not listed,
say so before you write code.

- **Virtual disks only:** never write to a real disk.
- **Disk space:** `.lab`, your scratch folder and the worktrees stay under 120 GB together. Check with `du -sh`
  before a large test. Over 120 GB, remove your own finished files first.
- **Clean up:** a test removes its virtual disks when it ends, also when it fails. `wob test` does it for you.
- **Small disks:** put an overlay on a base VM, as `tools/lab/vm.sh run` does. Never copy a whole disk.
- **No backup:** `.lab` can be lost at any time. Push what is worth keeping.
- **Load:** at most 4 VMs at the same time. More of them make tests fail for no real reason.
- **Tests:** every fix gets a test that fails without it. Say what you did not check.
- **Pull requests:** fill in the template, and get a fresh review of the last commit. At most 700 changed lines: see
  [the rule and its two exceptions](CONTRIBUTING.md#keep-it-small).
- **Merging:** only the maintainer merges. When yours is ready, say so and stop.
- **Commits:** never list an AI as an author, and add no `Co-Authored-By` line for one.
- **Style:** simple code, few comments, short sentences, plain ASCII.
