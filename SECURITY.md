# Report a security problem

A security problem is a bug that lets someone get around a protection. For example:

- A program without administrator rights reads a file that it should not read.
- A damaged or prepared disk runs code in Windows when you plug it in.
- The boot loader starts a changed driver while Secure Boot is on.

**Don't open a public issue for it.** Open the [Security tab](../../security) of this repository and choose "Report a
vulnerability". Only the maintainer sees your report. Say what someone can do, which commit you use, and how to repeat it.

I work on this alone, in my free time. I read each report, but I can't promise a date for the fix. Only the last commit
of `main` gets fixes.

**These are normal bugs, so [open an issue](../../issues/new/choose):** a crash, a lost file, or a Windows that doesn't
start. Is it already in [the known bugs](docs/roadmap.md#what-doesnt-work-yet)? Then you don't need to report it.

[Signature checks](docs/loader-signatures.md#what-is-protected-and-what-is-not) says what the boot loader protects today,
and what it doesn't.
