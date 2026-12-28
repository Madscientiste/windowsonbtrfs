# The boot loader

Quibble with our fixes. It shows the boot menu, then hands over to Microsoft's own loader, which can't read
btrfs by itself.

## What happens at a start

1. **The menu:** the computer starts `EFI\WindowsOnBtrfs\loader.efi`, which is ours. Microsoft's loader stays in
   its own place, `EFI\Microsoft\Boot\bootmgfw.efi`. Windows replaces that file when it updates its boot
   manager, so ours can't be there. Windows' own boot entry (`{bootmgr}`) also points to our file.
2. **The files:** our small `btrfs.efi` gives the firmware access to btrfs, and Microsoft's loader reads Windows
   through the firmware. For a snapshot, it shows the snapshot as if it were the whole disk.
3. **The note:** Microsoft's loader only tells Windows on which partition it starts. So we leave the disk's
   ID and the snapshot's number in the firmware's memory. Our driver reads that note.
4. **The hand-over:** Microsoft's loader starts Windows. Windows then gets the hypervisor, processor fixes, a
   random kernel address and the TPM's record of the start.

A menu entry does this with `/MSLOADER` in the `Options=` line of `freeldr.ini`. Without it, our own loader starts
Windows itself, without those four things. It also does so in three other cases:

- Microsoft's loader comes back with an error.
- The snapshot was hibernated. Its old session must not come back on a disk that changed.
- Secure Boot is on, and the [driver policy](../driver/policy/make.sh) is missing from the boot partition.
  Microsoft's loader would then refuse our driver.

**What this does not catch:** Microsoft's loader can stop on its own error screen, and then it never comes back.
That happens when the policy file is there but Windows refuses it. Restart, and pick "backup start" in the menu:
that entry has no `/MSLOADER`.

**Two disks with the same btrfs ID**, such as a copy made with `dd`, are not supported. Our loader, Microsoft's
loader and the driver could each pick another one. Unplug the copy before you start Windows.

## The files

- **`picker.cpp`:** the boot menu, with each Windows and its snapshots.
- **`hivelog.cpp`:** repairs the Windows registry after a power cut.
- **`sigcheck.cpp`:** checks the signature of each program the loader loads, when Secure Boot is on.
  `sigload.cpp` is its firmware side. The design is in [../../docs/loader-signatures.md](../../docs/loader-signatures.md).
- **`keys/`:** the certificates that the check trusts. `build.sh` adds the one of our btrfs driver.
- **`mbedtls-config.h`:** the parts of the Mbed TLS library that the check needs.
- **`patches/`:** our changes to Quibble's own files.
- **`build.sh`:** downloads Quibble, applies the patches and builds it.

`cargo wob build bootloader` writes to `.lab/quibble/`. Then `tools/lab/update-bootloader.sh VM` puts it in a VM.
