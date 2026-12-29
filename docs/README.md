# The docs

Start with the [README](../README.md) of the project. These pages go further.

## Use it

- **[Usage guide](guide.md):** install, update, go back to a snapshot, resize `C:`, use Secure Boot, and
  what to do when Windows doesn't start.
- **[Status](status.md):** what works, what doesn't, the speed, and each bug we fixed.
- **[NTFS tools we replace](alternatives.md):** what to use instead of tools such as `chkdsk`.

## Work on it

- **[Test lab](../tools/lab/README.md):** make and run the Windows virtual machines.
- **[Tests](../tests/README.md):** how a test is made, and how to run one.
- **[Plan](plan.md):** the goal and the steps.
- **[Roadmap](roadmap.md):** what comes later, and why it waits.
- **[Repository structure](decisions/2026-12-28-repo-structure.md):** why the folders are the way they are.
- **[Cleanup](cleanup.md):** what the project installed on the computer, and how to remove it.

## How it works

- **[The driver](../system/driver/README.md)** and **[the boot loader](../system/bootloader/README.md):** the
  code of each one.
- **[Windows checks for "NTFS"](ntfs-checks.md):** the parts of Windows that ask for the file system's name.
- **[File transactions](transactions.md):** groups of file changes that all happen, or none does.
- **[Shared permissions](permissions.md):** what Windows and Linux each allow on the same file.
- **[Store apps](store-apps.md):** the marks that Windows keeps on checked files, and the small change journal they need.
- **[Signature checks](loader-signatures.md):** what the boot loader checks with Secure Boot on.
- **[Research](research/):** notes on tools and on how Windows starts.

## Where a new page goes

- **About one part:** in the README of its folder.
- **About several parts:** here, with a line in this list.
- **A big choice:** one short page in [`decisions/`](decisions/), with its date in the name.
