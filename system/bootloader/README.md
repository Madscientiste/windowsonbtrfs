# The boot loader

Quibble with my fixes. It shows the boot menu, then hands over to Microsoft's own loader, which can't read
btrfs by itself.

## What happens at a start

1. **The menu:** the computer starts `EFI\WindowsOnBtrfs\loader.efi`, which is mine. Microsoft's loader stays in
   its own place, `EFI\Microsoft\Boot\bootmgfw.efi`. Windows replaces that file when it updates its boot
   manager, so mine can't be there. Windows' own boot entry (`{bootmgr}`) also points to my file.
   The menu leaves out a system that a normal user made: it looks at who owns its top folder and its
   Windows folder. When that can't be read, the menu shows it with "Unknown owner".
2. **The files:** my small `btrfs.efi` gives the firmware access to btrfs, and Microsoft's loader reads Windows
   through the firmware. For a snapshot, it shows the snapshot as if it were the whole disk.
3. **The note:** Microsoft's loader only tells Windows on which partition it starts. So the boot loader leaves the disk's
   ID and the snapshot's number in the firmware's memory. My driver reads that note. My own loader does the same.
4. **The hand-over:** Microsoft's loader starts Windows. Windows then gets the hypervisor, processor fixes, a
   random kernel address and the TPM's record of the start.

A menu entry does this with `/MSLOADER` in the `Options=` line of `freeldr.ini`. Without it, my own loader starts
Windows itself, without those four things. It also does so in four other cases:

- Microsoft's loader comes back with an error.
- The snapshot was hibernated. Its old session must not come back on a disk that changed.
- Secure Boot is on, and the [driver policy](../driver/policy/README.md) is missing from the boot partition.
  Microsoft's loader would then refuse my driver.
- Secure Boot is on, and this Windows refuses the policy: `CustomKernelSignerLockedEnabled` in its registry is 0. That is
  so in a snapshot from before the policy. When my loader can't read the registry, it does the same.

**What this does not catch:** Microsoft's loader can stop on its own error screen, and then it never comes back.
That happens when Microsoft's loader can't use the policy file, for example. Restart, and pick "backup start" in the menu:
that entry has no `/MSLOADER`.

**Two disks with the same btrfs ID**, such as a copy made with `dd`, are not supported. My loader, Microsoft's
loader and the driver could each pick another one. Unplug the copy before you start Windows.

## Where things are

`git blame` on a line leads to the commit that says why it is there. For the time before the folders, use
`git log --follow FILE`.

**`src/start/`:** what happens after a choice in the menu.

- `boot.cpp`: the start itself. It hands over to Microsoft's loader, or loads Windows by itself.
- `peload.cpp`: loads the kernel and the drivers. `apiset.cpp` loads the table that names Windows' libraries.
- `funcoverride.cpp`: picks the version of some kernel functions that fits the processor.
- `reg.cpp`: reads the Windows registry. `hivelog.cpp` repairs it after a power cut.
- `hw.cpp`: finds the disks and the rest of the hardware. `mem.cpp`: memory.
- `sleepnote.cpp`: tells if the disk changed since Windows hibernated. If so, Windows starts fresh.
  [This page](../../tools/lab/README.md#hibernation) explains it.
- `fault.cpp`: says where the loader's own start stops. The top right corner of the screen shows the current step, such as
  `linking file 47, btrfs.sys, to ntoskrnl.exe`. A processor fault also prints its place in `quibble.efi`.
- `bootlog.cpp`: writes each start in a log on the boot partition, before each main step.
  [This page](../../docs/boot-log.md) has its format.
- `once.cpp`: starts a snapshot once, when WoB Manager asked for it before the restart. It also tells Windows which version
  this loader is.
- `spare.cpp`: starts an older boot loader, when the last start failed and a person chooses it.
- `debug.cpp`: for a kernel debugger over the network.

**`src/menu/`:** what a person sees.

- `picker.cpp`: the boot menu, with each Windows and its snapshots.
- `menu.cpp`: reads `freeldr.ini`, the list of menu entries, and finds the snapshots of each Windows. It also
  draws the simple text menu. `print.cpp` draws text.

**`src/signatures/`:** checks each program that my loader loads, when Secure Boot is on.

- `sigcheck.cpp`: the check. `sigload.cpp`: its firmware side.
  [This page](../../docs/loader-signatures.md) has the design.
- `keys/`: the certificates that the check trusts. `build.sh` adds the one of my btrfs driver.
  One script there checks that certificate, and one turns all of them into code.
- `mbedtls-config.h`: the parts of the Mbed TLS library that the check needs.

**`src/btrfs/`:** the btrfs reader, `btrfs.efi`. It gives the firmware access to a btrfs disk. It only writes
to `hiberfil.sys`.

**In `src/` itself:** what the parts share. `win.h` describes what Windows expects from a loader.
`quibbleproto.h` is how the loader talks to the btrfs reader. `src/btrfs/` has a copy, so change both.

**`libs/`:** small libraries from others: zlib, zstd, xxHash and a random number generator (TinyMT). The large ones
are downloaded by `build.sh`, each pinned to one version.

`tools/wob build bootloader` writes to `.lab/bootloader/`. Then `tools/lab/update-bootloader.sh VM` puts it in a VM.

`BUILD=NAME` in front of both commands keeps your build apart from the others. Only give the second one a VM
that you made, because it writes into that VM.

## Where it comes from

Quibble is by Mark Harmstone (https://github.com/maharmstone/quibble, commit c830ce7), with Windows 11 support by
Jorgen Lundman and others. The btrfs reader is https://github.com/maharmstone/btrfs-efi, commit 75d1593. A fix from
a newer version does not come in by itself. Bring in each useful fix by hand, one commit per fix.

**Licence:** all of it, my changes from December 2026 included, is under the LGPL, version 3 or later. Its text is
in [LICENCE](LICENCE). It builds on the GPL, whose text is in [LICENCE.GPL](LICENCE.GPL). The code in `libs/` has its
own licence, at the top of its files or beside them. `src/btrfs/lzo.c` comes from LZO 0.22 by Markus Oberhumer,
from 1996, which was under the LGPL. The downloaded libraries have their own licences too.
