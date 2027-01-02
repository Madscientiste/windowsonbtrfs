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

- **Arch:** `edk2-ovmf swtpm wimlib cabextract mingw-w64-gcc cmake ninja btrfs-progs gptfdisk cdrtools uv`
- **Ubuntu:** `ovmf swtpm wimtools cabextract gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64
  cmake ninja-build gdisk genisoimage`, and [uv](https://docs.astral.sh/uv/)

Ubuntu's `btrfs-progs` can't make a compressed disk from a folder. The scripts then
download the project's own 7.3 build into `.lab/tools/` and check its hash.

## The three steps

**1. Build an install ISO.** `tools/lab/fetch-windows.sh 11` (or `10`) reads Microsoft's Windows
Update catalogue and downloads the Pro image. It checks the image's hash, then builds
`.lab/iso/win11.iso`. The browser download page can't be used by scripts any more.

**2. Install a base VM.** `tools/lab/vm.sh install win11 .lab/iso/win11.iso` installs Windows
with no questions asked. It uses `tools/lab/answer/autounattend.xml`: local account `lab`,
password `lab`, French keyboard, English menus.

During Setup, `specialize.ps1` registers a task that runs `finish.ps1` as SYSTEM at each
boot. `finish.ps1` waits for the desktop, checks that `lab` is an administrator, turns off Fast
Startup and installs the job runner. It then sends the Windows version to the host over
the serial port and shuts down. The base disk is made read-only after that. If
`finish.ps1` fails, `vm.sh` prints its error.

**3. Run a test.** `tools/lab/vm.sh run win11 JOBDIR [DISK...]` boots a throwaway copy of the
base VM. It only stores the changes on top of the base disk. The job travels on a small
FAT32 disk labelled `LABJOB`. At each logon, the runner runs `job\run.ps1`, saves its
output in `out\`, and shuts down. A job asks for a reboot by creating `job\reboot`. After
the VM stops, `out\` is copied to the run folder in `.lab/runs/`.

**4. Look at its files, and start it again.** `tools/lab/files.sh` reads and changes files on the boot partition and on
the job's disk, without starting Windows. With `RUN` as the folder of a run:

```sh
tools/lab/files.sh "$RUN" boot ls EFI/WindowsOnBtrfs
tools/lab/files.sh "$RUN" boot get EFI/WindowsOnBtrfs/freeldr.ini menu.ini
tools/lab/files.sh "$RUN" boot put menu.ini EFI/WindowsOnBtrfs/freeldr.ini
echo 2 | tools/lab/files.sh "$RUN" job put - job/round.txt
NEW_JOB=1 tools/lab/vm.sh again "$RUN"    # without NEW_JOB, Windows starts and the job stays over
```

It also takes the name of a base VM. It changes one only with the `BUILD=NAME` that made it, and never a disk that
another VM or a kept run needs.

## Watching a VM

Every VM shows its screen over VNC on `127.0.0.1:5901`, or on the next free port when another VM has that one. Open it
with Remmina or `gvncviewer 127.0.0.1:1`. `tools/lab/vm.sh shot DIR out.png` saves a screenshot without a viewer.

Windows sees the Hyper-V features, as on a Hyper-V host. `HYPERV=0 tools/lab/vm.sh ...` turns them off, and
`tools/wob test` does that by itself. The timers of Hyper-V always stay on, one for each processor. Without them, all
processors share one timer chip, and Windows can freeze.

## Asking a real Linux

`tools/lab/linux-vm.sh DISK.qcow2 SCRIPT` starts a small Linux on the disk of a stopped VM and runs `SCRIPT` in
it. It takes about 2 seconds. The Windows partition is `$WINDOWS` there. Use a copy of the disk when
the VM is still needed, because Linux can change it.

## The places for virtual machines

A computer has 4 places, and each running VM takes one. More VMs at once make tests fail for no real reason. All
checkouts share the places, and `tools/wob` uses the same ones.

- **Waiting is automatic:** `vm.sh`, `linux-vm.sh` and the tests wait for a free place before they start a VM. Nobody has
  to count VMs first.
- **A script of your own:** it can call `vm.sh` as often as it likes. To wait only once, start the whole script in a
  place: `tools/lab/place.py ./my-script.sh`. The place is free again when the script and all that it started have ended,
  also when it was killed. After Ctrl+Z, a script keeps its place: `fg` goes on with it, and `kill %1` ends it.
- **More VMs at once:** ask for them at the start, such as `tools/lab/place.py --vms 2 ./my-script.sh`. Without that, the
  second VM stops with an error. A test asks with `vms = 2` in its `test.toml`.
- **QEMU without `vm.sh`:** put `tools/lab/place.py` in front of the QEMU command.
- **`wob` in your script:** `wob` takes its own place. Under `tools/lab/place.py`, it stops with an error.
- **A program in the background,** such as a daemon: start it with `without_place` from `env.sh`. Otherwise it keeps the
  place for as long as it runs.
- **Disk space:** a VM only starts with 25 GB free. To limit what the lab uses, write a number of GB in
  `.lab/disk-limit`, such as `180`. The full path of other folders can follow, and they count too, like the worktrees.

## Tests

They are in [../../tests](../../tests/README.md).

## Booting Windows from btrfs

1. `apps/installer/build.sh` builds my install stick. [../../apps/installer/README.md](../../apps/installer/README.md) says what
   it needs first.
2. `tests/install/test.sh win11-btrfs` installs Windows from it, next to a small Linux. It keeps the result
   as the base VM `win11-btrfs`.
3. `tools/lab/update-driver.sh win11-btrfs` makes the base VM `win11-btrfs-patched`, with the driver from
   `system/driver/build.sh` and the boot loader from `system/bootloader/build.sh`. Build both first. With `BUILD=NAME`, it
   takes the two builds of that name and makes `win11-btrfs-NAME`. Tests run on `win11-btrfs`; give them
   `--vm win11-btrfs-NAME` to try your build.

After a new Quibble build, `tools/lab/update-bootloader.sh win11-btrfs-patched` puts it in that VM without installing
again. With `BUILD=NAME`, give it `win11-btrfs-NAME`, and put the same `BUILD=NAME` in front. It writes into the VM
itself, so only give it a VM that you made. The loader from before stays on the boot partition as the older one, and the
[boot log page](../../docs/boot-log.md#after-a-start-that-failed) says when the menu offers it.

`tools/lab/to-btrfs.sh win11` converts an NTFS base VM instead, into `win11-btrfs-converted`. With `BUILD=NAME`, it takes
the boot loader and the converter of that name, and makes `win11-btrfs-converted-NAME`.

**Running a script again:** with `BUILD=NAME`, these scripts replace the VM that they made before with that name. They
stop when another VM is made from it. A run that you kept in `.lab/runs` is broken after that, because it needs the old
disk. Without a name, the scripts stop when the VM exists.

## Secure Boot with the lab's own keys

`tools/lab/secure-boot.sh win11-btrfs-patched` makes the base VM `win11-btrfs-patched-secureboot`.
Its firmware has Secure Boot on, and only starts what the lab's own key or Microsoft's signed. The script signs
the boot loader and its btrfs reader, and turns test mode off. It needs `uv`.
With `BUILD=NAME`, give it `win11-btrfs-NAME`, and put the same `BUILD=NAME` in front. It then makes
`win11-btrfs-NAME-secureboot`.

- **The keys** are in `.lab/cache/secure-boot/`. They are for test VMs only.
- **The loader's own check:** with Secure Boot on, Quibble checks the signature of each program it loads,
  and refuses to start Windows when one fails. It trusts Microsoft's root for Windows and the lab's test
  certificate for my driver. [../../docs/loader-signatures.md](../../docs/loader-signatures.md) says what this
  protects and what it does not.
- **The driver policy:** `tools/lab/policy-template.sh win11` makes its first half, once, from an example inside that
  Windows. `tests/install` needs it with `SECURE_BOOT=1`. [The recipe](../../system/driver/policy/README.md) explains it.
- **Test mode:** with Secure Boot on, Quibble only passes a short list of harmless options from
  `freeldr.ini` to Windows. `TESTSIGNING` is not on it.
- **`BUILD=NAME`:** `tools/lab/update-bootloader.sh` and `tools/lab/secure-boot.sh` then take the loader that
  `system/bootloader/build.sh` built with the same `BUILD`.

## My own btrfs driver

The driver's source is in `system/driver/`. Its certificate is made on this
machine. These VMs use Windows' test mode, which also loads the driver later than at start-up.

1. `system/driver/build.sh` builds the driver in a container. `system/bootloader/build.sh` builds the boot loader, which
   the next step needs too.
2. `tools/lab/update-driver.sh win11-btrfs` makes the base VM `win11-btrfs-patched` with both.
   `tools/wob prove` and `--mine` do this once, then use `tools/lab/swap-driver.sh`: a small Linux writes the next driver
   into the same file, without starting Windows. The tests `install` and `install-laptop` keep the installer's own way.
3. `tools/lab/btrfs-progs/build.sh` builds a `btrfs check` without a false error on snapshots.
   `tools/lab/check-disk.sh` uses it.

## Hibernation

`shutdown /h` works with `C:` on btrfs. `finish.ps1` and `to-btrfs.sh` turn Fast Startup off: it would
make each shutdown a hibernation, and Linux could then change the disk under the saved session.

- **Saving:** Windows asks the driver where `hiberfil.sys` is on the partition, then writes the saved
  session there itself. The driver only answers when each byte of the file has one fixed place:
  one disk, no compression, no copy-on-write. Until the file is closed, it refuses a balance, a
  shrink and the removal of a disk.
- **Resuming:** Quibble reads the start of `hiberfil.sys`. When a session waits there, it starts
  Microsoft's boot manager. That one reads `winresume.efi` and the
  session through Quibble's btrfs reader. The reader writes only to `\hiberfil.sys`, where the
  resume loader marks the session as used, and flushes the disk after each write.
- **Any other start:** Quibble first wipes the start of the file, so the session can't come back
  later on a disk that has changed. This happens for a snapshot from the menu and for the option
  `/NORESUME` in `freeldr.ini`.
- **A snapshot that hibernated:** its session is never resumed, because another Windows may have changed the
  disk since. Quibble can't wipe that file, as snapshots can share its blocks. Quibble's own loader then
  starts the snapshot fresh. Most snapshots still share the file of the normal Windows. Quibble then sees the
  session there, so the normal entry resumes it, and any other entry wipes it for both.
- **A refused resume:** Microsoft's boot manager then asks for `winload.efi`, to start Windows
  itself. That start would skip my note for the driver, so Quibble's btrfs reader watches for it. Quibble wipes the session and restarts the machine,
  and Windows starts fresh. The same happens when the boot manager returns to Quibble.
- **A resume that never finished:** before it starts the boot manager, Quibble keeps a fingerprint
  of the session in a firmware variable. The same session at the next start means the attempt
  never finished. The boot manager stopped on its own screen, or the machine went down before the
  session was marked. Quibble then wipes it, and Windows starts fresh.
- **A disk that changed meanwhile:** when Linux wrote to the partition after Windows hibernated, the
  saved session can't come back. Windows starts fresh, and Linux's changes stay. Quibble sees this before it wakes
  Windows. For that, the driver leaves the checksum of the first superblock in a firmware variable, right before
  hibernation. Any change to the disk changes that checksum, also one that is only in Linux's log. When Quibble can't
  tell, Windows starts fresh too. After a wake, the driver compares it once more.
- **No checksum:** an older driver leaves none, and Windows may have hibernated before this Quibble was installed. Quibble
  then wakes Windows without this check, and only the driver compares.

## Crash dumps

After a blue screen, Windows writes a crash dump to the place of `pagefile.sys`. It does this itself, without the
driver. At each start it asks the driver for that place, and it remembers the answer through hibernation.

The driver only answers when the dump can't land in another file:

- **One fixed place:** the same rules as for `hiberfil.sys`, so one disk, one copy, and no compression. A balance and a
  shrink leave the page file where it is.
- **No snapshot shares it:** the driver refuses a page file that shares one block with a snapshot. This only counts for the
  first seconds: Windows makes a new page file at each start, and asks again. A snapshot made later shares that one until
  the next start. A dump can then change the snapshot's copy, just like normal paging. Until Windows has its new page
  file, it can't write a dump, and it logs event 46. So `wob-snapshot` leaves the page file out of its snapshots.
- **The disk that Windows started from:** a page file on another disk gets no dumps, because Quibble doesn't look at
  that disk.
- **A boot loader that looks first:** a blue screen can come right after a wake, before the driver has compared the disk.
  So Quibble must see a change before it wakes Windows. It leaves a note at each start, and without it there are no dumps.

With Hyper-V's features, a VM stops at a blue screen before the dump is written. Use `HYPERV=0` to see one.

## The boot menu and snapshots

Quibble first shows each Windows, and the default one starts after 3 seconds. "Snapshots" opens a
second page with the snapshots of each Windows, newest first. The arrow keys move, Enter starts or
opens, and Esc goes back.

The look follows Fluent, Microsoft's design style. The font is Selawik, which Microsoft gives away
under the Open Font License. The Windows logos are Microsoft's trademarks. They only
say which line starts Windows.

`apps/recovery/build.sh wob-snapshot.exe` builds a small Windows program that takes a snapshot of `C:`.
The snapshot goes in `C:\Snapshots`, and it is read-only.

Starting a snapshot never changes it. The driver sees that it is read-only, makes a writable copy beside
it, and runs Windows from that copy. The copy appears in the menu too, as "Copy of ...", and starting it
again continues where it stopped.

`wob-snapshot.exe keep` makes the Windows that runs now the normal one, the one that starts by default. It
only changes one marker on the disk. The replaced Windows stays in the menu: the first one, at the top of
the disk, is called "Previous Windows". To go back, start it and run `--keep` there.

- **The driver inside the snapshot matters.** A read-only snapshot can't start when its driver is
  from before 2026-12-28.
- **Copies are never deleted.** They grow as they are used.
- **Files go back in time too.** A document made after the snapshot is only in the replaced Windows.

## When Windows hangs or crashes

- **A crash:** `tools/lab/vm.sh` says "Windows crashed", and the error number is in the run's `crash.log`.
  `CRASH=pause` keeps the VM frozen instead of closing it.
- **A hang:** `tools/lab/debug/ram.py` saves the VM's memory, then `tools/lab/debug/stacks.py` shows what each thread waits for.
- **Wrong memory use:** `tools/lab/verify-driver.sh VM` makes a copy of the VM where Windows watches my
  driver with Microsoft's Driver Verifier. Windows stops at the first wrong memory access. Run any
  test on that copy. It takes about 3 minutes to reach the desktop.
- **Slowness:** `tools/lab/debug/profile.py` counts the functions where the processors spend their time.

## Remove the lab

Delete the `.lab` folder in the main checkout. It holds every virtual machine and download. Then remove the Docker images:

```sh
docker image rm lab-winbtrfs lab-installer windows-on-btrfs-stick
```
