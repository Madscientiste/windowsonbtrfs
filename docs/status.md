# Status

Stopped on 2026-12-26 at a clean point. The plan is in [plan.md](plan.md), the lab guide in
[../lab/README.md](../lab/README.md).

## Where it stands

- **Install ISOs:** built, Windows 11 26H2 (build 26300) and Windows 10 22H2.
- **Base VMs:** `win11` and `win10` are installed and reach the desktop. The last step, the
  first-logon script, has not run, so `lab/vm.sh run` refuses them for now.
- **Data-drive test:** written. Only its Linux half has been tried.
- **Quibble:** upstream and pull request 144 (Windows 11 24H2) both build and show their
  boot menu in an empty VM. Neither has booted Windows yet.

## The problem to fix first

Windows Setup created the account `lab` as a normal user, although
`lab/answer/autounattend.xml` asks for the Administrators group. The cause is unknown.
Without admin rights, the first-logon command stays queued in the registry (`RunOnce`)
and never runs. `lab` cannot approve the admin prompt either.

A likely fix is to do the setup in the `specialize` pass, which runs as SYSTEM. It can
copy the job runner and register its task before any user exists. The account also needs
to become an admin there. Then reinstall both VMs, about 20 minutes side by side.

## Things to remember

- **Hyper-V features:** `lab/vm.sh` turns them on (`hv_...`). Upstream Quibble can hang
  with them, so turn them off for its tests.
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
and the tools listed in plan.md.
