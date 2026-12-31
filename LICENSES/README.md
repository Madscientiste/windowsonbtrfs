# Licences

Copyright (c) 2026 Shaade Souza and contributors.

This project is under the GNU Lesser General Public License (LGPL), version 3 or any later version. Its text is
in [`LICENSE`](../LICENSE). It adds permissions to the GNU General Public License (GPL), version 3, so
[that text](GPL-3.0.txt) is here too.

The software comes without any warranty.

## Parts from other people

These parts keep the licence of the project they come from. My changes to them are under the same licence,
Copyright (c) 2026 Shaade Souza and contributors.

| Part | Comes from | Licence |
| --- | --- | --- |
| `system/driver/` | [WinBtrfs](https://github.com/maharmstone/btrfs), by Mark Harmstone | LGPL 3 or later |
| `system/driver/libs/zstd/` and `system/bootloader/libs/zstd/` | [zstd](https://github.com/facebook/zstd), by Meta | [BSD 3-clause](../system/driver/libs/zstd/LICENSE) |
| `system/driver/libs/zlib/` and `system/bootloader/libs/zlib/` | [zlib](https://github.com/madler/zlib), by Jean-loup Gailly and Mark Adler | [zlib](../system/driver/libs/zlib/LICENSE) |
| The driver's `blake2b-ref.c` and `blake2-impl.h` | [BLAKE2](https://github.com/BLAKE2/BLAKE2), by Samuel Neves | CC0, OpenSSL or Apache 2.0 |
| The driver's `sha256.c` | [sha-2](https://github.com/amosnier/sha-2) | public domain |
| The LZO code in the driver's `compress.c` | LZO, by Markus Oberhumer, and Reimar Doeffinger | LGPL 3 or later, as the file says |
| The driver's `fsrtl.c`, and a few definitions in `ubtrfs.c` | [ReactOS](https://github.com/reactos/reactos) | LGPL 2.1 or later |
| A few lines in the driver's `shellext/main.cpp` | [Wine](https://github.com/wine-mirror/wine) | LGPL 2.1 or later |
| `system/bootloader/` | [Quibble](https://github.com/maharmstone/quibble) and [btrfs-efi](https://github.com/maharmstone/btrfs-efi), by Mark Harmstone. [Windows 11 support](https://github.com/maharmstone/quibble/pull/144) by Jorgen Lundman and others | LGPL 3 or later |
| The boot loader's `libs/xxhash.c` and `xxhash.h` | [xxHash](https://github.com/Cyan4973/xxHash), by Yann Collet | BSD 2-clause |
| The boot loader's `libs/tinymt32.cpp` and `tinymt32.h` | [TinyMT](https://github.com/MersenneTwister-Lab/TinyMT), by Mutsuo Saito and Makoto Matsumoto | BSD 3-clause |
| The boot loader's `src/btrfs/lzo.c` | LZO 0.22, by Markus Oberhumer | LGPL 2 or later |
| The `btrfs.h` file of the driver and of the boot loader | WinBtrfs, by Mark Harmstone | public domain |
| `tools/converter/patches/` | [Ntfs2btrfs](https://github.com/maharmstone/ntfs2btrfs), by Mark Harmstone | [GPL 2](GPL-2.0.txt) or later |
| `tools/lab/btrfs-progs/patches/` | [btrfs-progs](https://github.com/kdave/btrfs-progs) | [GPL 2](GPL-2.0.txt) only |
| `apps/installer/screens/src/icons.blood` | [Fluent System Icons](https://github.com/microsoft/fluentui-system-icons), by Microsoft | [MIT](MIT-fluent-icons.txt) |
| The catalogue lookup in `tools/lab/fetch-windows.sh` | [quickemu](https://github.com/quickemu-project/quickemu) | [MIT](MIT-quickemu.txt) |

## Not covered

- **Windows:** the build scripts download it from Microsoft, and its own licence applies. The USB stick holds
  Microsoft's files, so don't share it.
- **The Windows logo:** it is a trademark of Microsoft, and the LGPL gives no right to use it. I show it only to say
  which line starts Windows. Its shapes are drawn in `system/bootloader/src/menu/picker.cpp` and
  `apps/installer/screens/src/draw.blood`, and the pictures in `docs/images/` show it too.
- **The driver policy:** it is not in this repository. [`template.ps1`](../system/driver/policy/template.ps1) makes it from
  `DefaultWindows_Enforced.xml`, an example of Microsoft that is inside your own Windows. So don't share the result.
- **Two public certificates of Microsoft:** `system/bootloader/src/signatures/keys/microsoft-root-2010.pem` and
  `tools/lab/certs/microsoft-root-2011.pem`.

## Built programs

The build scripts also download code and fonts. These parts end up inside the boot loader:

| Part | Licence |
| --- | --- |
| [FreeType](https://freetype.org) 2.13.0 | FreeType License, or GPL 2 or later. I use the FreeType License. Its BDF and PCF readers are under the MIT licence |
| [HarfBuzz](https://github.com/harfbuzz/harfbuzz) 6.0.0 | Old MIT |
| [Mbed TLS](https://github.com/Mbed-TLS/mbedtls) 3.6.8 | Apache 2.0, or GPL 2 or later. I use Apache 2.0 |
| [gnu-efi](https://github.com/ncroxon/gnu-efi) 4.0.4, only its header files | BSD 3-clause. A few files are BSD 2-clause with a patent clause |
| [Selawik](https://github.com/microsoft/Selawik) 1.01, a font by Microsoft | [SIL Open Font License 1.1](OFL-selawik.txt) |

The installer's screens, `stick.exe`, hold the standard library of [Blood](https://github.com/anomalyco/blood)
0.0.25, under the MIT licence. Two Selawik font files lie beside them. WoB Manager, `wob-manager.exe`, holds the
same library, and the `ui` library of Blood, with the same licence. Its letters and icons come from the fonts of Windows. The Rust programs hold the libraries listed
in `Cargo.lock`, and Rust's own standard library. Programs built with GCC also hold small parts of GCC and
mingw-w64.

The USB stick also holds three ready-made files of WinBtrfs 1.10: `mkbtrfs.exe`, `ubtrfs.dll` and
`shellbtrfs.dll`.

Whoever shares a built program must add the licence texts of its parts, also of the parts in the first table.
`apps/installer/licences.sh` collects them, and the USB stick has them in its folder `wob/licences`.

Portions of the boot loader are copyright (c) 2023 The FreeType Project (https://freetype.org). All rights reserved.
