# The boot loader

Quibble with our fixes. It takes the place of the Windows boot loader, because Microsoft's can't read
btrfs.

- **`picker.cpp`:** the boot menu, with each Windows and its snapshots.
- **`hivelog.cpp`:** repairs the Windows registry after a power cut.
- **`patches/`:** our changes to Quibble's own files.
- **`build.sh`:** downloads Quibble, applies the patches and builds it.

`cargo wob build bootloader` writes to `.lab/quibble/`. Then `lab/update-bootloader.sh VM` puts it in a VM.
