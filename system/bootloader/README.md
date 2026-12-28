# The boot loader

Quibble with our fixes. It takes the place of the Windows boot loader, because Microsoft's can't read
btrfs.

- **`picker.cpp`:** the boot menu, with each Windows and its snapshots.
- **`hivelog.cpp`:** repairs the Windows registry after a power cut.
- **`sigcheck.cpp`:** checks the signature of each program the loader loads, when Secure Boot is on.
  `sigload.cpp` is its firmware side. The design is in [../../docs/loader-signatures.md](../../docs/loader-signatures.md).
- **`keys/`:** the certificates that the check trusts. `build.sh` adds the one of our btrfs driver.
- **`mbedtls-config.h`:** the parts of the Mbed TLS library that the check needs.
- **`patches/`:** our changes to Quibble's own files.
- **`build.sh`:** downloads Quibble, applies the patches and builds it.

`cargo wob build bootloader` writes to `.lab/quibble/`. Then `tools/lab/update-bootloader.sh VM` puts it in a VM.
