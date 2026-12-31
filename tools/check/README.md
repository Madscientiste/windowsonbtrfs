# Code checks

Well-known tools read the code and refuse common mistakes. All of them run in one Docker image, so nothing is installed
on your computer. After the first run, they need no internet until `Cargo.lock` or the `Dockerfile` changes.

```sh
tools/check/check.sh            # what is staged for the next commit
tools/check/check.sh --all      # every file, as it is now
tools/check/check.sh update     # keeps the counts that went down
tools/check/test.sh             # proves that each check can fail
```

To run the first one at each commit, turn on the hook once: `git config core.hooksPath .githooks`.

- **A merge without a conflict:** Git runs no `pre-commit` for it. Use `--all` after a merge.
- **Your own hooks for all repositories:** the project's hooks run your `pre-commit` and your `commit-msg` first. Git skips your other ones.

## What is checked

| Name | Tool | Settings |
| --- | --- | --- |
| `lines` | none: a code file has at most 500 lines | `run.py` |
| `copied-lines` | jscpd: the same code of 100 words or more, in two places | `jscpd.json` |
| `rustfmt`, `clippy` | Rust's own tools. Clippy runs for Linux and for Windows | `rustfmt.toml` |
| `shfmt`, `shellcheck` | shell scripts | `.editorconfig`, `.shellcheckrc` |
| `powershell` | PSScriptAnalyzer. A script must also run in PowerShell 5.1, which Windows 11 has | `powershell.psd1` |
| `clang-format` | C and C++, only the lines that changed since `main` or the last commit | `.clang-format` |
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
