# Code checks

Well-known tools read the code and refuse common mistakes. All of them run in one Docker image, so nothing is installed
on your computer. After the first run, they need no internet until `Cargo.lock` or the `Dockerfile` changes.

```sh
tools/check/check.sh            # what is staged for the next commit
tools/check/check.sh --all      # every file, as it is now
tools/check/check.sh update     # keeps the counts that went down
tools/check/test.sh             # proves that each check can fail
tools/check/push.py             # before a push: all of this, and what a push makes public
tools/check/push.py --text FILE # the text of a pull request
```

## Before a push

`tools/check/push.py` checks the commits of your branch, and prints only what is wrong. It takes about half a minute.

- **The code:** every file as it is in your last commit, with `check.sh`.
- **An AI as an author:** in the name of the author, and in a line such as `Co-Authored-By`.
- **Private text:** home folders, addresses of private networks, and the names of your user and your computer. It looks at
  the lines, the file names and the programs of each commit, because a push keeps the older ones too. It also looks at the
  name of the branch. A value that the project already has is fine, and so is a commit that `dev` already has.
- **Plain ASCII:** in messages and new lines. A file that already had other characters may get more of them. The
  screens of `wob` may draw lines and bars.
- **The size:** over 700 changed lines, it prints a note. It is no failure, because
  [the rule has two exceptions](../../CONTRIBUTING.md#keep-it-small).

It compares with the branch that your open pull request goes into, or else with `dev` of the real project. In a
fork, `tools/dev.sh --fetch` gets that one. For a branch on top of another one, name that one:
`tools/check/push.py origin/OTHER-BRANCH`.

**Your own private words** go in `~/.config/wob/private-words`, with one regular expression per line. They never belong in
this repository. The output only gives the number of the line, never the word:

```text
docs/guide.md:12: line 3 of your list of private words (commit 1a2b3c4)
```

**The exit code** is 0 when nothing is wrong, 1 for a problem, and 2 when a check could not run.

## The hooks

A hook is a script that Git starts by itself. The project has two: `pre-commit` checks what is staged, and `pre-push` runs
`push.py` for each branch that you push. First look if you have hooks for all your repositories:

```sh
git config --global core.hooksPath
```

- **It prints nothing:** turn the project's hooks on, once per clone: `git config core.hooksPath .githooks`.
- **It prints a folder:** don't do that. Git would then skip your own hooks. The project's hooks run your `pre-commit`,
  `commit-msg` and `pre-push` first, but none of your others. Two ways are left:
  - **Your hooks call those of the repository,** in `.git/hooks`: put these lines in `.git/hooks/pre-push`, and make
    it executable.
  - **They don't:** run `tools/check/push.py` yourself before each push.

```sh
#!/bin/sh
check="$(git rev-parse --show-toplevel)/tools/check/push.py"; [ ! -x "$check" ] || exec "$check" --hook
```

**A merge without a conflict:** Git runs no `pre-commit` for it. The check before the push covers it.

## What is checked

| Name | Tool | Settings |
| --- | --- | --- |
| `lines` | none: a code file has at most 500 lines | `run.py` |
| `copied-lines` | jscpd: the same code of 100 words or more, in two places | `jscpd.json` |
| `rustfmt`, `clippy` | Rust's own tools. Clippy runs for Linux and for Windows | `rustfmt.toml` |
| `shfmt`, `shellcheck` | shell scripts | `.editorconfig`, `.shellcheckrc` |
| `powershell` | PSScriptAnalyzer. A script must also run in PowerShell 5.1, which Windows 11 has | `powershell.psd1` |
| `clang-format` | C and C++, only the lines that changed since `dev` or the last commit | `.clang-format` |
| `rules` | ast-grep: which part of the code may do what | `rules/` |

- **Broken settings:** when a tool can't work or complains, the check fails too.
- **Copied code:** `lines` and `copied-lines` leave out whole files from other projects. `COPIED` in `run.py` lists them.
- **My driver and boot loader:** they started as copies too, but I change them, so they count.

## The rules

Each file in `rules/` is one rule and says why it exists. The file with the same name in `rule-tests/` has good and bad code.

The rules catch mistakes. They don't stop a person who wants to get around them.

- **`import-table`:** in the boot loader, only `peload.cpp` reads the import table of a driver.
- **`disk-write`:** in the driver, only the files that write to the disk today may do it.
- **`wob-output`:** in `apps/wob`, only `src/ui/` prints.

Rust code in the driver gets stricter settings of Clippy: no `unwrap`, no `expect`, no `panic!` and no `list[i]`. They
start to count when `system/driver/core` exists. They apply to that crate and to each of the project's crates that it uses.
A crate that needs Rust's standard library doesn't compile there.

## Old code

`baseline.txt` has one line for each file with old findings, such as `apps/resize/src/main.rs copied-lines=21 rustfmt=1`.
A count may go down, never up.

- **You made one smaller:** run `tools/check/check.sh update`, and commit `baseline.txt` too.
- **A count is too high:** repair your change. The check shows the first 20 findings of that file, also the old ones,
  because it can't tell them from yours.
- **It has to go up, or an old file got a new name:** change `baseline.txt` by hand in the same commit. Say why in the pull
  request. `update` never does this, so a reviewer always sees it. For a copy that stays, raise both files.

## A new version of a tool

Change its address and its hash in the `Dockerfile`. Then run `check.sh --all`: a new version can find new things.
