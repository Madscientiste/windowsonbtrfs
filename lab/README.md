# The test lab

Windows VMs in QEMU, for testing btrfs on Windows. Nothing needs root, and
no VM can reach the network: each one has a virtual network card with outside access cut
off (`restrict=on`).

Large files live in `.lab/` in the main checkout, which git ignores. Every worktree uses
that same folder. Set `LAB` to use another one, with a short path: Linux refuses a socket
path over 107 characters. The scripts create the folder with copy-on-write turned off
(`chattr +C`), because VM disks on btrfs are slow with it on.

## What it needs

The scripts run on Arch and on Ubuntu 22.04. Both need KVM, QEMU, xorriso, mtools, jq,
curl, git and Python. The other packages are:

- **Arch:** `edk2-ovmf swtpm wimlib cabextract mingw-w64-gcc cmake ninja btrfs-progs`
- **Ubuntu:** `ovmf swtpm wimtools cabextract gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64
  cmake ninja-build`

Ubuntu's `btrfs-progs` can't make a compressed disk from a folder. The scripts then
download the project's own 7.3 build into `.lab/tools/` and check its hash.

## The three steps

**1. Build an install ISO.** `lab/fetch-windows.sh 11` (or `10`) reads Microsoft's Windows
Update catalogue and downloads the Pro image. It checks the image's hash, then builds
`.lab/iso/win11.iso`. The browser download page can't be used by scripts any more.

**2. Install a base VM.** `lab/vm.sh install win11 .lab/iso/win11.iso` installs Windows
with no questions asked. It uses `lab/answer/autounattend.xml`: local account `lab`,
password `lab`, French keyboard, English menus.

During Setup, `specialize.ps1` registers a task that runs `finish.ps1` as SYSTEM at each
boot. `finish.ps1` waits for the desktop, checks that `lab` is an administrator, turns off Fast
Startup and installs the job runner. It then sends the Windows version to the host over
the serial port and shuts down. The base disk is made read-only after that. If
`finish.ps1` fails, `vm.sh` prints its error.

**3. Run a test.** `lab/vm.sh run win11 JOBDIR [DISK...]` boots a throwaway copy of the
base VM. It only stores the changes on top of the base disk. The job travels on a small
FAT32 disk labelled `LABJOB`. At each logon, the runner runs `job\run.ps1`, saves its
output in `out\`, and shuts down. A job asks for a reboot by creating `job\reboot`. After
the VM stops, `out\` is copied to the run folder in `.lab/runs/`.

## Watching a VM

Every VM shows its screen over VNC on `127.0.0.1:5901`. Open it with Remmina or
`gvncviewer 127.0.0.1:1`. `lab/vm.sh shot DIR out.png` saves a screenshot without a
viewer.

Upstream Quibble can hang when Windows sees the Hyper-V features. `HYPERV=0 lab/vm.sh ...`
turns them off.

## Asking a real Linux

`lab/linux-vm.sh DISK.qcow2 SCRIPT` starts a small Linux on the disk of a stopped VM and runs `SCRIPT` in
it. It takes about 15 seconds. The Windows partition is `/dev/vda3` there. Use a copy of the disk when
the VM is still needed, because Linux can change it.

## Tests

- **`tests/data-drive/test.sh`:** Linux makes an 8 GiB btrfs disk with zstd compression
  and 212 seed files. Windows installs WinBtrfs 1.10, reads the seed files, then writes,
  renames, deletes, links and snapshots files. Linux then runs `btrfs check` with data
  checksums and reads every file back with `btrfs restore`. The report is `report.md` in
  the run folder.
- **`tests/boot/job`:** runs in a Windows that boots from btrfs. It checks that `C:` is Btrfs,
  writes a 50 MB file, reboots, and checks that the file is intact.
- **`tests/features/job`:** tries the file features that Windows programs use, then Windows'
  own repair and install tools. Run it on the NTFS VM too, to know which failures are normal.
- **`tests/power-cut/test.sh VM [CUTS]`:** stops the VM dead while it writes, starts it again, and
  checks that no file Windows had called safe is lost.
- **`tests/registry-cut/test.sh VM [CUTS]`:** the same for a value in Windows' registry. With `WAIT=40`
  the cut lands while Windows copies the registry, so the boot loader has to repair it.
- **`tests/hive-log/test.sh DISK`:** runs the boot loader's registry repair on Linux. It uses the disk
  of a VM that was stopped dead, then damaged copies of its registry.
- **`tests/full-disk/job`:** fills the disk. Windows must say that there is no space, keep the
  older files, and work again after a delete.
- **`tests/snapshot/test.sh VM`:** takes snapshots, breaks Windows on purpose, then picks a
  snapshot in the boot menu. The old state must be back.
- **`tests/safe-write-cut/test.sh VM [CUTS]`:** three programs overwrite parts of their files, and
  Windows confirms each write as safe. The power is cut, and every confirmed write must still be there.
  When a cut leaves the driver's log on the disk, a real Linux kernel replays that log on a copy. It has
  to find the same writes.
- **`tests/linux-log/test.sh VM`:** the other way round. Linux writes to a file on the Windows disk
  and crashes, so the change is only in Linux's log. Windows must find it.
- **`tests/low-memory/test.sh VM [SECONDS]`:** a VM with 3 GB of memory runs a program that wants 4 GB,
  while four others save files. Windows must not freeze. `KEEP=1` leaves a frozen VM running.
- **`tests/hibernate/test.sh VM`:** Windows hibernates, and must go on where it was at the next
  start. The power is cut right after: the saved session must be unusable by then. Windows then
  hibernates twice more. The first time, the VM comes back with less memory. The second time, the
  boot manager's settings are hidden, so it stops on its error screen. Both times, Windows must
  then start fresh.
- **`tests/changed-while-asleep/test.sh VM [--untouched]`:** Windows hibernates while it writes, and
  Linux then adds 200 files to its disk. Windows must start fresh, and the 200 files must stay whole.
  With `--untouched` Linux adds nothing, and Windows must go on where it was.
- **`tests/windows-update/test.sh VM`:** installs a real monthly Windows update (a 5 GB download),
  restarts, and compares the version number. Run it on an NTFS VM too, to know that the update is good.
- **`tests/random-writes/test.sh VM [SECONDS]`:** four programs change files at random, and compare
  each file with a copy in memory. Then again after a reboot.
- **`tests/benchmark/test.sh ROUNDS VM VM...`:** compares the speed of the same Windows in several
  VMs. Run nothing else on the machine during it.

## Booting Windows from btrfs

1. `lab/build-quibble.sh master` builds the boot loader, with the fixes in `quibble/patches/`.
2. `lab/build-ntfs2btrfs.sh` builds the tool that converts NTFS to btrfs.
3. `lab/to-btrfs.sh win10 master` makes the base VM `win10-btrfs-master`.
4. `HYPERV=0 lab/vm.sh run win10-btrfs-master lab/tests/boot/job` runs the boot test.

After a new Quibble build, `lab/update-quibble.sh win10-btrfs-master` puts it in that VM
without converting again.

## Secure Boot with our own keys

`lab/secure-boot.sh win11-btrfs-pr144-patched` makes the base VM `win11-btrfs-pr144-patched-secureboot`.
Its firmware has Secure Boot on, and only starts what our own key or Microsoft's signed. The script signs
the boot loader and its btrfs reader, and turns test mode off. It needs `uv`.

- **The keys** are in `.lab/cache/secure-boot/`. They are for test VMs only.
- **The limit:** Quibble does not check the Windows files that it loads. Windows' kernel does not check
  our driver either, because the loader hands it over at start.

## Our own btrfs driver

The driver is WinBtrfs 1.10 with the fixes in `winbtrfs/patches/`. Its certificate is made on this
machine. These VMs use Windows' test mode, which also loads the driver later than at start-up.

1. `lab/build-winbtrfs.sh` builds the driver in a container.
2. `lab/patch-driver.sh win11-btrfs-pr144` makes the base VM `win11-btrfs-pr144-patched` with it.
3. `lab/build-btrfs-progs.sh` builds a `btrfs check` without a false error on snapshots.
   `lab/check-disk.sh` uses it.

`--experimental` on the first two adds the patches in `winbtrfs/experimental/`, which are not safe
for daily use.

## Hibernation

`shutdown /h` works with `C:` on btrfs. `finish.ps1` and `to-btrfs.sh` turn Fast Startup off: it would
make each shutdown a hibernation, and Linux could then change the disk under the saved session.

- **Saving:** Windows asks the driver where `hiberfil.sys` is on the partition, then writes the saved
  session there itself. The driver only answers when each byte of the file has one fixed place:
  one disk, no compression, no copy-on-write. Until the file is closed, it refuses a balance, a
  shrink and the removal of a disk.
- **Resuming:** Quibble reads the start of `hiberfil.sys`. When a session waits there, it starts
  Microsoft's boot manager, `bootmgfw-microsoft.efi`. That one reads `winresume.efi` and the
  session through Quibble's btrfs reader. The reader writes only to `\hiberfil.sys`, where the
  resume loader marks the session as used, and flushes the disk after each write.
- **Any other start:** Quibble first wipes the start of the file, so the session can't come back
  later on a disk that has changed. This happens for a snapshot from the menu and for the option
  `/NORESUME` in `freeldr.ini`.
- **A refused resume:** Microsoft's boot manager then asks for `winload.efi`, to start Windows
  itself. Quibble's btrfs reader sees that. Quibble wipes the session and restarts the machine,
  and Windows starts fresh. The same happens when the boot manager returns to Quibble.
- **A resume that never finished:** before it starts the boot manager, Quibble keeps a fingerprint
  of the session in a firmware variable. The same session at the next start means the attempt
  never finished. The boot manager stopped on its own screen, or the machine went down before the
  session was marked. Quibble then wipes it, and Windows starts fresh.
- **The limit:** nothing stops Linux from mounting the partition while Windows is hibernated.
  A resume after that damages the disk.

## The boot menu and snapshots

Quibble shows each Windows with its snapshots below it, newest first. The arrow keys and Enter pick
one, and the normal Windows starts after 5 seconds.

`lab/snapshot/build.sh snapshot.exe` builds a small Windows program that takes a snapshot of `C:`.
The snapshot goes in `C:\Snapshots`. Starting a snapshot also changes it, like any Windows.

## When Windows hangs or crashes

- **A crash:** `lab/vm.sh` says "Windows crashed", and the error number is in the run's `crash.log`.
  `CRASH=pause` keeps the VM frozen instead of closing it.
- **A hang:** `lab/ram.py` saves the VM's memory, then `lab/stacks.py` shows what each thread waits for.
- **Wrong memory use:** `lab/verify-driver.sh VM` makes a copy of the VM where Windows watches our
  driver with Microsoft's Driver Verifier. Windows stops at the first wrong memory access. Run any
  test on that copy. It takes about 3 minutes to reach the desktop.
- **Slowness:** `lab/profile.py` counts the functions where the processors spend their time.
