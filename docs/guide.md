# Usage guide

How to install Windows on btrfs, update it, go back to a snapshot, and change the size of `C:`.

> [!WARNING]
> **Virtual machines only.** Nothing was tried on a real computer yet. This guide uses the project's test
> lab, which runs Windows in a virtual machine (VM) on your Linux computer.

## Install

Follow the [quick start](../README.md#quick-start) first. Its last command installs Windows from our USB
stick, in a VM named `win11-btrfs`:

```sh
mkdir -p .lab/vms
tests/install/test.sh win11-btrfs
```

The script answers Windows' questions for you. The account is `lab`, its password is `lab`, and the keyboard
is French. The VM shuts down when the installation is finished.

To install by hand, read [the installer's page](../apps/installer/README.md). It lists the commands on the
stick. A new stick opens a command window. Its screens are a separate program, and
[their page](../apps/installer/screens/README.md) says how to add them.

## Open your Windows

The lab was made for tests: a VM does one job, then shuts down. To use Windows yourself, give it a job that
only waits.

1. Make a folder with that job. Put our two tools in it.

   ```sh
   mkdir -p .lab/session
   echo 'Start-Sleep 86400' > .lab/session/run.ps1
   apps/recovery/build.sh .lab/session/snapshot.exe
   apps/resize/build.sh
   cp target/x86_64-pc-windows-gnu/release/wob-resize.exe .lab/session/
   ```

2. Start Windows. `RUN_DIR` is the folder where the VM keeps its changes. Use this command only once per
   folder: a second time, it erases your changes and starts over.

   ```sh
   RUN_TIMEOUT=8h RUN_DIR="$PWD/.lab/runs/my-windows" tools/lab/vm.sh run win11-btrfs .lab/session
   ```

3. Open a VNC viewer on `127.0.0.1:5901`. It shows the screen of the VM.

4. In Windows, open the disk named `LABJOB`. Its `job` folder holds `snapshot.exe` and `wob-resize.exe`.
   Copy both to `C:\`.

To stop, shut Windows down from its Start menu. The script then says that "the job never finished". That is
normal here, because the job only waits.

To continue later with the same Windows:

```sh
RUN_TIMEOUT=8h tools/lab/vm.sh again .lab/runs/my-windows
```

After 8 hours, the script stops the VM as if the power was cut. Shut Windows down before that.

## Take a snapshot

A snapshot is a saved state of `C:`. Take one before a risky change, such as an update or a new driver.

Open a terminal as administrator in Windows, and give the snapshot a label:

```bat
C:\snapshot.exe "Before the update"
```

It prints the new folder, such as `C:\Snapshots\2026-12-28 20.45 Before the update`. Nothing takes snapshots
by itself yet.

## Go back to a snapshot

1. Restart Windows. The boot menu waits 3 seconds, so press an arrow key.
2. Choose **Snapshots**, and press Enter.
3. Choose a snapshot, and press Enter.

Windows starts as it was at that moment. The snapshot itself never changes: you run a copy of it. The copy
is in the menu too, with "Copy of" in its name.

**To keep it:** the next start still uses the old Windows. To make the one you are in the normal one, run
this as administrator:

```bat
C:\snapshot.exe --keep
```

**To undo that:** the Windows you replaced stays in the menu. The first one is called "Previous Windows".
Start it, and run `--keep` there. No test covers this step yet.

Good to know:

- **Your files go back too.** A document made after the snapshot is only in the Windows you replaced.
- **Copies stay on the disk.** Nothing deletes them, and they grow as you use them.
- **The tool must be in the snapshot.** Copy `snapshot.exe` to `C:\` before you take the first one.

## Update

### Windows

The December 2026 update (KB5143899) installs, and Windows works after it. A yearly version upgrade is not
tested yet.

The VM has no internet, so Windows Update can't run in `my-windows`. This test downloads the update, about
5 GB, and installs it in a throwaway copy:

```sh
tests/windows-update/test.sh win11-btrfs
```

### Our driver and boot loader

Build them again, make a new stick, and install a new VM from it:

```sh
cargo wob build driver
cargo wob build bootloader
cargo wob build installer
tests/install/test.sh win11-btrfs-new
```

Your old VM stays as it was. Its files are not in the new one. There is no simple way yet to update the driver
inside a Windows you already use.

## Resize C:

Windows' own tools can't resize a btrfs `C:`. `wob-resize` does it instead. Open a terminal as administrator,
and look at the sizes first. This changes nothing:

```bat
C:\wob-resize.exe show C:
```

**To grow,** there must be free space right behind the partition of `C:`. This takes all of it:

```bat
C:\wob-resize.exe grow C:
```

**To shrink,** Windows must stop using some files first:

1. Turn off the page file, hibernation and memory dumps. [The page of `wob-resize`](../apps/resize/README.md)
   says where each one is.
2. Restart Windows.
3. Delete `C:\DumpStack.log.tmp` if it is still there, and restart once more.
4. Give the new size in bytes. This example is 60 GiB:

   ```bat
   C:\wob-resize.exe shrink C: --size 64424509440
   ```

5. Turn the page file, hibernation and memory dumps on again.

A shrink can take minutes, because it moves files first.

## Coming later

- **Secure Boot:** this part waits for work that is not finished. Secure Boot must be off while you install.
- **When Windows doesn't start:** this part waits for the same work. Until then, try
  [a snapshot](#go-back-to-a-snapshot).
