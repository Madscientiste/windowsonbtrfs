# Contributing

Thank you for helping. This page says how to report a problem, send a change, and use AI for it.

## Report a bug or suggest an idea

[Open an issue](../../issues/new/choose) and choose one of the two forms. For a bug, the most useful part is the list of
steps that make it happen again.

For a large change, open an issue before you write the code. We can then agree on the idea first.

## Set up the project

The [usage guide](docs/guide.md#install) installs Windows on btrfs in a virtual machine. The
[test lab page](tools/lab/README.md) lists what your computer needs, and the [docs](docs/README.md) explain each part.

**Only use virtual disks.** Never run a test on a real disk, because a mistake can erase it.

## Send a change

1. Make a branch from `main`. Keep it to one subject.
2. Write simple code with few comments. A comment says why, not what.
3. Add a test that fails without your fix. The [test page](tests/README.md) shows how a test is made.
4. Run the tests that need no virtual machine, then the ones for the part you changed.

   ```sh
   cargo wob test --layer quick
   ```

5. Write commit messages like `fix(driver): keep the messages about one disk in order`.
6. Open a pull request and fill in its template. Say what you did not test.

Every change gets a review before it is merged.

## Using AI

You may use AI, under strict rules. A pull request that breaks one of them is closed.

**Only these models may write code or text for a pull request:**

- Claude Opus
- Gemini 4 Neon
- GPT-6 Astra

To use another model, ask in an issue first.

**The rules:**

- **Follow the guidelines.** The AI must read [AGENTS.md](AGENTS.md) and this page before it starts, and follow both.
- **Name the model.** Say in the pull request which one you used, and for what.
- **Understand your change.** Read every line before you send it. You answer the questions of the review yourself.
- **Run the tests yourself.** Never send a result that an AI only claims.
- **Don't list an AI as an author.** Commits have no `Co-Authored-By` line for an AI.

## Licence

Your change is shared under the licence of the project, the [LGPL](LICENSE), version 3 or later. If you copy code from
another project, check that its licence allows it. Then add it to [the list](LICENSES/README.md).
