# Status

Updated on 2026-12-26. The plan is in [plan.md](plan.md), the lab guide in
[../lab/README.md](../lab/README.md).

## Where it stands

- **Machine:** the work moved from the laptop to the devbox on 2026-12-26. The ISOs and
  VMs were built again there.
- **Scripts:** changed to run on Arch and Ubuntu 22.04. They were
  tested in an Ubuntu 22.04 container. Both Quibble versions built, and the firmware started
  in a VM with a virtual TPM. The Linux half of the data-drive test passed.
- **Base VMs:** `win10` (build 19045) and `win11` (build 26300) install with no help.
- **Data-drive test, Windows 10 and 11:** all four checks pass with WinBtrfs 1.10. Windows and
  Linux read each other's files with the right hashes, and `btrfs check` finds no error.
  Windows' own `compact` command fails on btrfs, so Windows does not compress what it writes.
- **Quibble:** has not booted Windows yet. The next step is `lab/to-btrfs.sh win10 master`,
  which has not run yet.

## The admin account problem, solved

Windows Setup created the account `lab` as a normal user, although the answer file asks for
an administrator. The cause was the computer's name, `LAB`. When a computer and a user
share a name, Windows reads `lab` as the computer, so Setup could not add the user to the
Administrators group. The computer is now `LAB-VM`, and `lab` is an administrator.

## Things to remember

- **swtpm on Ubuntu:** its AppArmor profile looked like it could block QEMU's connection
  to the virtual TPM. It did not on the devbox.
- **Ntfs2btrfs:** version 20260810 needs CMake 3.28, and Ubuntu 22.04 has 3.22.
  `lab/build-ntfs2btrfs.sh` builds it in a container.
- **Hyper-V features:** `lab/vm.sh` turns them on. Upstream Quibble can hang with them,
  so set `HYPERV=0` for its tests.
- **Windows 11 version:** the VM is build 26300, and the Quibble patch is for 26100. A
  24H2 VM may be needed.
- **Rattle:** its build asks for 32 GB of memory. The laptop has 31.5 GB, the devbox 62 GB.
- **Devbox disk space:** 111 GB free on 2026-12-26, shared with the homelab. The lab used
  48 GB on the laptop. Keep it under 60 GB there: delete the downloaded images in
  `.lab/iso/cache` once the ISOs are built, and old test runs.
- **Typing into a VM:** `lab/type.py SOCKET "text" +ctrl+shift+ret` types on the French
  keyboard layout.

## Moving to another machine

Git holds the scripts and docs. The ISOs and VMs are in `.lab/`, which git ignores.
`lab/fetch-windows.sh` and `lab/vm.sh install` rebuild them. The other machine needs KVM
and the tools listed in the lab guide.
