# The docs

Start with the [README](../README.md) of the project. These pages go further.

## Use it

- **[Usage guide](guide.md):** install, update, go back to a snapshot, resize `C:`, use Secure Boot, and
  what to do when Windows doesn't start.
- **[Status](status.md):** what works, what doesn't, the speed, and the test machines.
- **[NTFS tools we replace](alternatives.md):** what to use instead of tools such as `chkdsk`.
- **[A drive for Linux and Windows](shared-drive.md):** share one btrfs drive that both write.

## Work on it

- **[Contributing](../CONTRIBUTING.md):** how to send a change, and the rules for using AI.
- **[Test lab](../tools/lab/README.md):** make and run the Windows virtual machines.
- **[Tests](../tests/README.md):** how a test is made, and how to run one.
- **[Roadmap](roadmap.md):** what comes later, and why it waits.
- **[Repository structure](decisions/2026-12-28-repo-structure.md):** why the folders are the way they are.

## Where it goes

- **[Requirements](requirements.md):** a proposal of what must work before we call it ready, and in which order.
- **[Architecture](architecture.md):** the plan for our own driver and boot loader, its order, and the way back.
- **[The details](architecture-details.md):** who owns what, and how the parts talk, for whoever builds them.
- **[One home for each job](homes.md):** where each job of the driver belongs.
- **[Tools for the tests](test-tools.md):** a proposal for the next `wob` commands, for less space and time.

## How it works

- **[The driver](../system/driver/README.md)** and **[the boot loader](../system/bootloader/README.md):** the
  code of each one.
- **[Windows checks for "NTFS"](ntfs-checks.md):** the parts of Windows that ask for the file system's name.
- **[File transactions](transactions.md):** groups of file changes that all happen, or none does.
- **[Shared permissions](permissions.md):** what Windows and Linux each allow on the same file.
- **[Store apps](store-apps.md):** the marks that Windows keeps on checked files, the small change journal they need,
  and the driver's name.
- **[Secure Boot with your own keys](../system/driver/policy/README.md):** how Windows accepts a driver without Microsoft's
  signature.
- **[Signature checks](loader-signatures.md):** what the boot loader checks with Secure Boot on.
- **[Research](research/):** notes on tools and on how Windows starts.

## Where a new page goes

- **About one part:** in the README of its folder.
- **About several parts:** here, with a line in this list.
- **A big choice:** one short page in [`decisions/`](decisions/), with its date in the name.
