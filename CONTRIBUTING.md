# Contributing

Thank you for helping. This page says how to report a problem and how to send a change. It also has the rules for using AI.

## Report a bug or suggest an idea

[Open an issue](../../issues/new/choose) and choose one of the two forms. Write about one problem or one idea per issue.
A real example is the most useful part.

A security problem doesn't go in an issue. [This page](SECURITY.md) says how to report it in private.

Each issue gets two kinds of labels:

- **Its type:** `type: bug`, `type: feature` or `type: docs`.
- **Its state:** `status: triage` means that nobody has checked it yet. `status: ready` means that the maintainer agrees
  with it, and that you can build it.

A small fix needs no issue. For a new feature, open an issue first, and wait for `status: ready` before you write the code.

## Set up the project

The [usage guide](docs/guide.md#install) shows how to install Windows on btrfs in a virtual machine. The
[test lab page](tools/lab/README.md) lists what your computer needs, and the [docs](docs/README.md) explain each part.

**Only use virtual disks.** Never run a test on a real disk, because a mistake can erase it.

## Send a change

1. Make a branch from `dev`. Keep it to one subject. `main` only holds [what is released](#releases).
2. Write simple code. Follow [the rule for comments](#comments).
3. Add a test that fails without your fix. The [test page](tests/README.md) shows how a test is made.
4. While you work, run the test of the part you changed. `tools/wob` needs [Rust](https://rustup.rs) 1.95 or newer, or
   Docker:

   ```sh
   tools/wob test NAME --mine      # on the driver and boot loader of your files
   ```

   `--mine` builds both, and makes a virtual machine (VM) that has them. Without it, a test uses an older build.

5. Write commit messages like `fix(driver): keep the messages about one disk in order`.
6. Get your branch ready. This needs Docker, and the packages of [the test lab](tools/lab/README.md#what-it-needs), which
   are known for Arch and Ubuntu only. It also works from a fork, and on a computer that can't run a VM:

   ```sh
   tools/wob pr setup
   ```

   It merges the newest `dev`, checks your commits, and runs the tests that your changes need. Then it prints the "Tested"
   part of the pull request. It never pushes. [Its page](apps/wob/README.md) has an example. When a check fails, see
   [the page of the checks](tools/check/README.md). The [test page](tests/README.md#how-much-testing-is-enough) says how
   much testing is enough.

7. Push, open a pull request to `dev`, and fill in its template. GitHub proposes `main`, so change that. Say
   what you did not test. If there is an issue, name it on the first line.
8. After a later commit, run `tools/check/push.py` before each push. Git can do that by itself, but
   [read this first](tools/check/README.md#the-hooks) if you have hooks of your own.

## Comments

A comment says only what the code can't: a reason, a limit, or a surprise. If the code already says it, leave the comment
out. This one is useful, because the code can't show the reason:

```c
// Somebody unplugged the disk. Nothing can be written to it any more.
if (is_gone(Status))
    return true;
```

This one is noise, because the line below it says the same:

```c
// Add one to the number of errors.
errors++;
```

- **Short:** plain sentences, in plain ASCII. One or two lines are enough most of the time.
- **No history:** a comment describes the code as it is now. The commit message says what changed.
- **No old code:** remove it, because git keeps it.
- **No notes for later:** open an issue instead of a `TODO`.
- **Scripts and functions:** a script starts with what it does and how to call it. A function can have a short
  description, when its name and arguments don't say what it does.

Code from other projects keeps its own comments. A new comment in those files follows this rule.

## Keep it small

A pull request changes at most **700 lines**. Added and removed lines both count. GitHub shows them at the top of the pull
request, such as `+420 -130`, which makes 550.

When a change is larger, split it into pull requests that each work on their own. For example, send the driver's part with
its test first, then the installer's part.

Only two kinds of change may be larger:

- **A useful refactor:** the code gets a better structure, and does the same as before.
- **Many renames or moves:** for example, after the folders were restructured.

Such a pull request holds nothing else, so no fix and no new feature. Its "Why" says what makes it larger.

## How a pull request is handled

1. **Review:** someone who did not write the change reads all of it, at its last commit. This can be a person or an AI.
2. **What blocks it:** a bug, a missing part, something nobody asked for, or a broken rule, such as the size limit. So does a
   "Tested" line without its command and result. Taste does not block.
3. **Fixes:** each finding gets a fix, or the maintainer decides to keep it as it is. The Review part of the pull request
   says which.
4. **New commits:** a review counts for one commit only. After the last review that
   [its zone allows](tests/README.md#how-much-testing-is-enough), the maintainer only looks at what the fixes changed.
5. **Red changes:** the first review of a change that can lose files or stop Windows is by Claude Fable or Claude Mythos.
   The maintainer asks for it. One such review can cover several pull requests of the same part. It names the last
   commit of each one.
6. **Merge:** only the maintainer merges, with a merge commit. Its last review has passed by then, and the maintainer
   has looked at the fixes made after it.

The label `hold` means that a pull request waits for a decision of the maintainer. Nobody merges it until the label is
gone.

## Releases

Two branches never go away:

- **`dev`** gets each pull request.
- **`main`** is the last release. It is what a visitor sees first.

A release moves `main` to the same commit as `dev`, and puts a version tag on it, such as `v0.2.0`. Only this
tag holds the version of the project. The numbers in the `Cargo.toml` files are not used for it, and the driver shows the version
of WinBtrfs. Only the maintainer makes a release, with one command:

```sh
tools/release.sh            # shows the last release, and what is new on dev
tools/release.sh minor      # shows it again, builds and asks, then releases v0.2.0 after v0.1.3
```

- **`patch`** is for fixes, **`minor`** for new features, and **`major`** for a large step, such as the first version that is
  no longer experimental.
- **The list of changes** comes from the commits that start with `feat` or `fix`. So a clear commit message matters: people
  read it on the page of the release.
- **`main` never gets a commit of its own.** Don't merge `dev` into it with a pull request, because that adds one.

A release also holds the setup file of WoB Manager, and what it installs: the driver and the programs. It has no USB
installer yet. [How to make one](docs/signing.md) has all steps, for the maintainer.

## Using AI

You may use AI, under strict rules. A pull request that breaks one of them is closed.

**Only these models may write code or text for a pull request:**

- Claude Opus 5.5 and 5.6
- Claude Mythos
- Claude Fable
- Gemini 4 Neon
- GPT-6 Astra

To use another model, ask first, with the "Ask for a feature" form. Any model may review a change.

**The rules:**

- **Follow the guidelines.** The AI must read [AGENTS.md](AGENTS.md) and this page before it starts, and follow both.
- **Name the model.** The last line of the pull request says it: "Built by Claude Opus 5.6 at high effort."
- **Understand your change.** Read every line before you send it. You answer the questions of the review yourself.
- **Check the results yourself.** An AI may run the tests, but read their output. Never send a result that it only claims.
- **Don't list an AI as an author.** Commits have no `Co-Authored-By` line for an AI.

## Licence

Your change is shared under the licence of the part you change. For most of the project, that is the [LGPL](LICENSE),
version 3 or later. Parts from other projects keep their own licence, and [this list](LICENSES/README.md) names them.

If you copy code from another project, check that its licence fits the part it goes into. Then add it to the list.
