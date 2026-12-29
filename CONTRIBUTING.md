# Contributing

Thank you for helping. This page says how to report a problem and how to send a change. It also has the rules for using AI.

## Report a bug or suggest an idea

[Open an issue](../../issues/new/choose) and choose one of the two forms. For a bug, the most useful part is the list of
steps that make it happen again.

For a large change, open an issue before you write the code. We can then agree on the idea first.

## Set up the project

The [usage guide](docs/guide.md#install) shows how to install Windows on btrfs in a virtual machine. The
[test lab page](tools/lab/README.md) lists what your computer needs, and the [docs](docs/README.md) explain each part.

**Only use virtual disks.** Never run a test on a real disk, because a mistake can erase it.

## Send a change

1. Make a branch from `main`. Keep it to one subject.
2. Write simple code with few comments. A comment says why, not what.
3. Add a test that fails without your fix. The [test page](tests/README.md) shows how a test is made.
4. Run the tests that need no virtual machine, then the ones for the part you changed. The
   [test page](tests/README.md#the-layers) says which ones to run before a merge.

   ```sh
   cargo wob build bootloader      # once: two of the quick tests need it
   cargo wob test --layer quick
   cargo wob test NAME
   ```

5. Write commit messages like `fix(driver): keep the messages about one disk in order`.
6. Open a pull request and fill in its template. Say what you did not test.

Every change gets a review before it is merged.

## Using AI

You may use AI, under strict rules. A pull request that breaks one of them is closed.

**Only these models may write code or text for a pull request:**

- Claude Opus, any version
- Gemini 4 Neon
- GPT-6 Astra

To use another model, ask first, with the "Ask for a feature" form. Any model may review a change.

**The rules:**

- **Follow the guidelines.** The AI must read [AGENTS.md](AGENTS.md) and this page before it starts, and follow both.
- **Name the model.** Say in the pull request which one you used, and for what.
- **Understand your change.** Read every line before you send it. You answer the questions of the review yourself.
- **Check the results yourself.** An AI may run the tests, but read their output. Never send a result that it only claims.
- **Don't list an AI as an author.** Commits have no `Co-Authored-By` line for an AI.

## Licence

Your change is shared under the licence of the part you change. For most of the project, that is the [LGPL](LICENSE),
version 3 or later. Parts from other projects keep their own licence, and [this list](LICENSES/README.md) names them.

If you copy code from another project, check that its licence fits the part it goes into. Then add it to the list.
