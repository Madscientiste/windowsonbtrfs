# The core is tested on a simulated disk, with Linux as the judge

Approved by Shaade on 30 December 2026.

## The problem

`tests/hard-cut` cuts the power at 12 moments, and takes about 10 minutes. A mistake in the order of two writes can
hide between those moments. We want every moment, and in seconds.

## The options

- **A formal language, such as TLA+:** it checks a model of the save. But the model is a second copy, and the real
  code can differ from it.
- **A proven program, with [Rattle](../research/toolchain-survey.md#5-rattle):** it makes programs for Linux only, and
  calls itself an unmaintained preview.
- **A simulated disk under the real code:** a test can stop after any step, and lose any write that was not flushed.

## The choice

The simulated disk. Linux judges the result, with `btrfs check` and a mounted disk. Our own reader never judges our
own writer alone, because both could share the same mistake.

- **Every write, flush and erase goes through the plan of the core.** One outside it would be invisible to the test.
- **Every "yes, your file is safe" is remembered.** After each power cut, the test compares the disk with it. A small
  trial found this way that [one number for each file](../architecture-details.md#is-it-safe) loses files.
- **Other work runs between two steps of a save,** in random order: open readers, writes, a shrink, removed areas, and
  failed writes. A small trial of this found nine wrong designs in seconds.
- **It doesn't test the C code that carries out the steps.** So `hard-cut` and `failing-disk` stay required there.
