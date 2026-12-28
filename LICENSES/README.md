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
| `system/bootloader/` | [Quibble](https://github.com/maharmstone/quibble), by Mark Harmstone | LGPL 3 or later |
| `tools/converter/patches/` | [Ntfs2btrfs](https://github.com/maharmstone/ntfs2btrfs), by Mark Harmstone | [GPL 2](GPL-2.0.txt) or later |
| `tools/lab/btrfs-progs/patches/` | [btrfs-progs](https://github.com/kdave/btrfs-progs) | [GPL 2](GPL-2.0.txt) only |
| `apps/installer/screens/src/icons.blood` | [Fluent System Icons](https://github.com/microsoft/fluentui-system-icons), by Microsoft | [MIT](MIT-fluent-icons.txt) |
| `tools/lab/fetch-windows.sh`, the catalogue lookup | [quickemu](https://github.com/quickemu-project/quickemu) | [MIT](MIT-quickemu.txt) |

## Not covered

- **Windows:** the build scripts download it from Microsoft, and its own licence applies. The USB stick holds
  Microsoft's files, so don't share it.
- **The Windows logo:** it is a trademark of Microsoft. The boot menu and the pictures in `docs/images/` show it.
- **The driver policy:** `system/driver/policy/policy.xml` starts from a file that comes with Windows,
  `DefaultWindows_Enforced.xml`. `template.bin` is made from it.
