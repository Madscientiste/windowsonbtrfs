# Licences

Copyright (c) 2026 Shaade and contributors.

This project is under the GNU Lesser General Public License (LGPL), version 3 or any later version. Its text is
in [`LICENSE`](../LICENSE). It adds permissions to the GNU General Public License (GPL), version 3, so
[that text](GPL-3.0.txt) is here too.

The software comes without any warranty.

## Parts from other people

These parts keep the licence of the project they come from:

| Part | Comes from | Licence |
| --- | --- | --- |
| `system/driver/` | [WinBtrfs](https://github.com/maharmstone/btrfs), by Mark Harmstone | LGPL 3 or later |
| `system/driver/src/zstd/` | [zstd](https://github.com/facebook/zstd), by Meta | [BSD](../system/driver/src/zstd/LICENSE) |
| `system/driver/src/zlib/` | [zlib](https://github.com/madler/zlib), by Jean-loup Gailly and Mark Adler | [zlib](../system/driver/src/zlib/LICENSE) |
| The driver's `blake2b-ref.c` and `blake2-impl.h` | [BLAKE2](https://github.com/BLAKE2/BLAKE2), by Samuel Neves | CC0, OpenSSL or Apache 2.0 |
| The driver's `sha256.c` | [sha-2](https://github.com/amosnier/sha-2) | public domain |
| The LZO code in the driver's `compress.c` | LZO, by Markus Oberhumer, and Reimar Doeffinger | LGPL 3 or later, as the file says |
| The driver's `fsrtl.c` | [ReactOS](https://github.com/reactos/reactos) | LGPL 2.1 or later |
| `system/bootloader/` | [Quibble](https://github.com/maharmstone/quibble) and [btrfs-efi](https://github.com/maharmstone/btrfs-efi), by Mark Harmstone | LGPL 3 or later |
| `tools/converter/patches/` | [Ntfs2btrfs](https://github.com/maharmstone/ntfs2btrfs), by Mark Harmstone | [GPL 2](GPL-2.0.txt) or later |
| `tools/lab/btrfs-progs/patches/` | [btrfs-progs](https://github.com/kdave/btrfs-progs) | [GPL 2](GPL-2.0.txt) only |
| `apps/installer/screens/src/icons.blood` | [Fluent System Icons](https://github.com/microsoft/fluentui-system-icons), by Microsoft | [MIT](MIT-fluent-icons.txt) |
| `tools/lab/fetch-windows.sh` | [quickemu](https://github.com/quickemu-project/quickemu) | [MIT](MIT-quickemu.txt) |

## Not covered

- **Windows:** the build scripts download it from Microsoft, and its own licence applies. The USB stick holds
  Microsoft's files, so don't share it.
- **The Windows logo:** it belongs to Microsoft, and the LGPL gives no right to use it. Its shapes are drawn in
  `system/bootloader/picker.cpp` and `apps/installer/screens/src/draw.blood`. The pictures in `docs/images/` show
  it too. Replace it before this project becomes public.
- **The driver policy:** `system/driver/policy/policy.xml` starts from a file that comes with Windows,
  `DefaultWindows_Enforced.xml`. `template.bin` is made from it. Only our changes are under the LGPL.
- **Two public certificates of Microsoft:** `system/bootloader/keys/microsoft-root-2010.pem` and
  `tools/lab/certs/microsoft-root-2011.pem`.

## Built programs

The build scripts also download code and fonts that end up in the built programs. The boot loader holds Mbed TLS,
FreeType, HarfBuzz and the Selawik font. The installer's screens hold Selawik too. The Rust programs hold the
libraries listed in `Cargo.lock`. Whoever shares a built program must add the licences of these parts.
