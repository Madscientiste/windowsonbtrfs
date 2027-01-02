# Usage guide

How to install Windows on btrfs, update it, go back to a snapshot, change the size of `C:`, and use Secure
Boot. The last part says what to do [when Windows doesn't start](#when-windows-doesnt-start).

> [!WARNING]
> **Be careful with your data.** This is experimental, and it may lose files. I test it heavily so that things don't go
> wrong, but with data you can never be safe enough. Before you install it on the computer you use every day, back up your
> important files on another disk, and check that you can restore them.

Since 29 December 2026, I use it every day on my laptop, a Lenovo Yoga Pro 7 (14IMH9). It has an Intel Core Ultra 7
155H, 32 GB of memory and two NVMe disks. It starts three systems: Arch Linux, a Windows 11 on NTFS, and a Windows 11
on btrfs.

This guide uses a virtual machine (VM) on a Linux computer, so you can try everything without a risk for your disks.
For a real computer, [the installer's page](../apps/installer/README.md) says how to make the USB stick and what it
does.

## Install

> [!WARNING]
> I don't recommend converting an existing Windows from NTFS to btrfs. It mostly works, but it may cause unknown
> issues or leave Windows in a bad state. Install a new Windows, as below.

These steps install Windows on btrfs in a virtual machine named `win11-btrfs`, on your Linux computer.

**You need:** Linux with KVM, [Docker](https://docs.docker.com/get-docker/), [uv](https://docs.astral.sh/uv/),
`sgdisk` and free disk space. Plan for about 60 GB. KVM is the part of Linux that runs virtual machines.
The package of `sgdisk` is `gptfdisk` on Arch and `gdisk` on Ubuntu.

1. **Check your computer.** This says what is missing, and how to fix it.

   ```sh
   tools/wob setup
   ```

2. **Get Windows 11.** This downloads it from Microsoft.

   ```sh
   tools/lab/fetch-windows.sh 11
   ```

3. **Build the three parts.** The last command makes the USB stick, as a file.

   ```sh
   tools/wob build driver
   tools/wob build bootloader
   tools/wob build installer
   ```

4. **Install.** This starts the stick in a virtual machine, and keeps the new Windows as `win11-btrfs`.

   ```sh
   mkdir -p .lab/vms
   tests/install/test.sh win11-btrfs
   ```

5. **Watch it.** While step 4 runs, open a VNC viewer on `127.0.0.1:5901`. It shows the screen of the
   virtual machine.

The script answers Windows' questions for you. The account is `lab`, its password is `lab`, and the keyboard
is French. The VM shuts down when the installation is finished.

To install by hand, read [the installer's page](../apps/installer/README.md). It lists the commands on the
stick. A new stick opens a command window. Its screens are a separate program, and
[their page](../apps/installer/screens/README.md) says how to add them.

## Open your Windows

The lab was made for tests: a VM does one job, then shuts down. To use Windows yourself, give it a job that
only waits.

1. Make a folder with that job. Put the setup of WoB Manager in it.

   ```sh
   mkdir -p .lab/session
   echo 'Start-Sleep 86400' > .lab/session/run.ps1
   apps/setup/build.sh .lab/session/WoB-Manager-Setup.exe
   ```

2. Start Windows. `RUN_DIR` is the folder where the VM keeps its changes. Use this command only once per
   folder: a second time, it erases your changes and starts over.

   ```sh
   RUN_TIMEOUT=8h RUN_DIR="$PWD/.lab/runs/my-windows" tools/lab/vm.sh run win11-btrfs .lab/session
   ```

3. Open a VNC viewer on `127.0.0.1:5901`. It shows the screen of the VM.

4. In Windows, open the disk named `LABJOB`. Its `job` folder holds `WoB-Manager-Setup.exe`. Copy it to your
   Downloads folder, and open it there. It adds WoB Manager to the Start menu, and turns the daily snapshots on.

To stop, shut Windows down from its Start menu. The script then says that "the job never finished". That is
normal here, because the job only waits.

To continue later with the same Windows:

```sh
RUN_TIMEOUT=8h tools/lab/vm.sh again .lab/runs/my-windows
```

After 8 hours, the script stops the VM as if the power was cut. Shut Windows down before that.

**One VM at a time:** shut this Windows down before you run another command of this guide that starts a VM. Both
would use the same screen address, and the second one would stop with an error.

**For Hyper-V or WSL 2:** put `NESTED=1` in front of the command that starts Windows. The VM can then run
virtual machines itself.

## Take a snapshot

A snapshot is a saved state of `C:`. Take one before a risky change, such as an update or a new driver.

Open **WoB Manager** in the Start menu, and choose "Take a snapshot". Windows also takes one each day by itself. The
settings can turn that off.

In a terminal as administrator, this does the same:

```bat
cd "C:\Program Files\Windows on btrfs"
wob-snapshot take "Before the update"
```

It prints the new folder, such as `C:\Snapshots\2026-12-28 20.45 Before the update`.

The newest 7 daily ones stay. Before those, Windows keeps one of each week, for 4 weeks. If you had WoB Manager before
it could do that, turn it on in the card "Automatic snapshots". There you can also keep one of each month.

The ones you take yourself always stay. To keep an automatic one too, open its menu and choose "Keep this one".

## Go back to a snapshot

In WoB Manager, choose "Try it" beside a snapshot. Or use the boot menu, also when Windows doesn't start:

1. Restart Windows. The boot menu waits 3 seconds, so press an arrow key.
2. Choose **Snapshots**, and press Enter. This line only shows when you have a snapshot.
3. Choose a snapshot, and press Enter.

Windows starts as it was at that moment. The snapshot itself never changes: you run a copy of it. The copy
is in the menu too, with "Copy of" in its name.

**To return:** restart once more, or choose "Restart and return" in WoB Manager.

**To stay:** open WoB Manager there, and choose "Keep this Windows". From then on, the PC starts this one.

**To undo that:** the Windows you replaced stays in the menu. The first one is called "Previous Windows".
Start it, and choose "Keep this Windows" there. No test covers this step yet.

Good to know:

- **Your files go back too.** A document made after the snapshot is only in the Windows you replaced.
- **Files you make in the copy stay there.** After you return, look in `C:\Snapshots`, in the folder with "Copy of" in its
  name. For a daily snapshot it is in `C:\Snapshots\Daily`. When your normal Windows is a copy too, both are under
  `C:\$Root\Snapshots`.
- **Copies stay on the disk,** and they grow as you use them. WoB Manager shows each one, and can delete
  it. This can take ten minutes or more.
- **WoB Manager must be in the snapshot.** Put it on `C:` before you take the first one.

## Update

### Windows

The December 2026 update (KB5143899) installs, and Windows works after it. A yearly version upgrade is not
tested yet.

The VM has no internet, so Windows Update can't run in `my-windows`. This test downloads the update, about
5 GB, and installs it in a throwaway copy:

```sh
tests/windows-update/test.sh win11-btrfs
```

### Windows on btrfs itself

WoB Manager looks for a new version once a day, when you open it. It never installs one by itself.

1. Open **WoB Manager**, and choose **Updates**. The page shows what changed.
2. Choose **Install**. It takes the snapshot "Before the update" first, and goes on only when that worked.
3. Choose **Restart now**. The page then says which driver runs.

**With Secure Boot on,** the page first shows **Look for the key**, once. A new boot loader has to be signed with the key of your PC.
WoB Manager looks for it on your Linux disk, where `sbctl` keeps it. When it finds none, you choose the folder.

An update changes the boot loader, the driver and the programs. The boot loader from before stays as a spare.

**If Windows doesn't start after that:** [go back](#go-back-to-a-snapshot) to "Before the update".

**No WoB Manager yet, or no "Updates" in it?** Download `WoB-Manager-Setup.exe` from the page of the
[last release](https://github.com/Madscientiste/windowsonbtrfs/releases), and open it. Windows may warn that it doesn't know
this file, because it has no paid certificate.

### The driver and boot loader in a VM

A new driver goes into a new VM, `win11-btrfs-patched`. It needs the old VM, so keep both. The new VM also
gets the boot loader you built last.

```sh
tools/wob build driver
tools/wob build bootloader
tools/lab/update-driver.sh win11-btrfs
```

It starts from the Windows you installed. What you changed in `my-windows` is not in it. The script
stops if `win11-btrfs-patched` already exists.

To change only the driver of a Windows that is already installed, use [the update scripts](../tools/driver-update/README.md).
They keep the old driver for the way back.

## Open your Linux files

Windows shows the btrfs disks of a Linux as drives, and needs no setup for them. It can read them, but not write to
them. [The installer's page](../apps/installer/README.md#what-happens-on-the-stick) says how to allow
writes on one disk. Make a backup of that disk first.

A private file of Linux stays private. The first account of a new Windows is linked to the first user of the Linux, so
it can open that user's files. [This page](permissions.md) has all the rules.

## Resize C:

Windows' own tools can't resize a btrfs `C:`, so Windows on btrfs brings its own.

**To make it bigger,** at least 1 GB must be free right behind the partition of `C:`.

1. Open WoB Manager, then **Drives**.
2. Click **Make it bigger**. The question says the new size. It takes all the free space there.

If the power goes off, nothing is lost. If it stopped halfway, the page says that a part of the partition is not used yet.
Click **Use this space** there.

**The button is not there?** Press Windows+X, and open **Disk Management**. The black part named "Unallocated" must touch
the right side of `C:`. Something else can be there, often Windows' recovery partition or a Linux. Only delete a partition
when you know what it is, and need nothing on it.

**To make it smaller,** you need a terminal as administrator. Look at the sizes first. This changes nothing:

```bat
cd "C:\Program Files\Windows on btrfs"
.\wob-resize show C:
```

Windows must stop using some files before a shrink:

1. Turn off the page file, hibernation and memory dumps. [The page of `wob-resize`](../apps/resize/README.md)
   says where each one is.
2. Restart Windows.
3. Delete `C:\DumpStack.log.tmp` if it is still there, and restart once more.
4. Give the new size in bytes. This example is 60 GiB:

   ```bat
   .\wob-resize shrink C: --size 64424509440
   ```

5. Turn the page file, hibernation and memory dumps on again.

A shrink can take minutes, because it moves files first.

## Use Secure Boot

Secure Boot is a setting of the computer. It only lets signed programs start. My driver is not signed by
Microsoft, so two things are needed. **[The recipe](../system/driver/policy/README.md) makes both, step by step.**

- **Your own keys,** which sign the boot loader. The computer must trust them. The first one is called the
  platform key.
- **A policy file,** signed with the platform key. It tells Microsoft's loader to trust the driver. Each person makes
  their own.

The order matters:

1. Put the signed boot loader and the policy file on the stick.
2. Install with Secure Boot **off**.
3. Turn it **on** before Windows starts for the first time. Windows decides at that start whether it accepts
   the policy.

Windows then knows that Secure Boot is on. Its own update task can change the lists of trusted and blocked keys in
the firmware, as on any PC. Those lists count for every system on the computer. So prepare this first:

- **Another Windows with BitLocker:** save its recovery key. BitLocker can ask for it after such a change.
- **Linux that starts with shim,** the small loader that Microsoft signed: update it. Windows can block old versions.
- **A way back:** make sure that you can open the firmware's settings and turn Secure Boot off.

With your own platform key, [event 1803](https://support.microsoft.com/en-au/topic/understanding-secure-boot-events-1802-and-1803-29a045f3-54bd-464b-bd16-d5989f82885d)
in Windows' System log is normal. Windows can only add Microsoft's newest update key when the owner of the platform
key signed it, and that owner is you.

**Windows is already installed, without the policy file?** Then my own loader starts it, and Docker, WSL 2 and memory integrity
don't work. Open a terminal as administrator, turn it on, and restart at once:

```bat
"C:\Program Files\Windows on btrfs\wob-update.exe" hypervisor on
```

It takes a snapshot, makes the policy file and turns off Smart App Control. [The page of the updater](../apps/updater/README.md#the-hypervisor-with-secure-boot-on)
says what it needs and how to turn it off.

In the lab, two commands do all of this. The first one makes the policy's first half in the VM `win11`, once. Install
`xxd` before, which often comes with the editor Vim. Without it, the second command stops, and the error does not say
why.

```sh
tools/lab/policy-template.sh win11
SECURE_BOOT=1 tests/install/test.sh win11-btrfs-sb
```

These keys are for test VMs only. [The installer's page](../apps/installer/README.md#secure-boot-and-the-first-start)
says which files go on a stick.

## When Windows doesn't start

Try these in order. WoB Manager has the same steps on its page **Help**, so take a picture of them with your phone.

### 1. Use the backup start

Restart, and choose **Windows on btrfs (backup start)** in the boot menu. It is the same Windows, with the same
files. Only the way it starts is different: it uses my loader alone, without Microsoft's.

This helps when the normal start stops on an error screen. Memory integrity and Hyper-V don't run in this mode,
so use it to repair, not every day.

### 2. Go back to a snapshot

If the backup start fails too, Windows itself is probably broken. [Start a snapshot](#go-back-to-a-snapshot). If
it works, choose "Keep this Windows" in WoB Manager there.

### 3. No boot menu at all

Open the computer's own boot list, and choose **Windows on btrfs**. The installer adds that line. In the
lab, press Esc as soon as the VM starts to open that list.

### It stopped after you turned on Secure Boot

Windows may have refused the policy file. That happens when the file was missing, or Secure Boot was still off,
at its first start. The
backup start doesn't need the policy. For the normal start, install again in the order above.

### Windows says that Secure Boot is unsupported

There are five causes:

- **The computer has no Secure Boot at all.** Its firmware is too old, or starts Windows in the old BIOS way. Windows then says
  this with every loader.
- **Windows only ever started with the backup start.** Start it once with the normal entry. Check first that the policy
  file is in place. Keep Secure Boot on: with it off, Windows could decide for good to refuse the btrfs driver in a normal
  start. If Windows stops on an error screen, restart and choose the backup start.
- **An older Windows.** Run `winver`: the number after the dot must be 8521 or more. If not, update Windows. The boot
  loader prints "this loader does not know its kernel" here too, but a newer loader doesn't help.
- **An update of Windows that the boot loader doesn't know yet.** The loader prints the same line, and the number is 8521 or
  more. Everything else works. Update the boot loader.
- **A Windows with another kernel than build 26100.** The loader prints nothing about it. Everything else works. Windows 11
  25H2 is not one of them: `winver` shows 26200, but its kernel is build 26100.

### Find out why it crashed

Open WoB Manager, then **Help**. It says in one sentence how the last start went. **Save** puts a report on your desktop.

After a blue screen, Windows restarts and keeps a small crash dump: a file of a few MB with a part of the memory. You
find it in `C:\Windows\Minidump`, with the date in its name. Microsoft's free program WinDbg opens it, and often names the
driver that failed.

> [!WARNING]
> **A crash dump can hold personal data,** such as the ID of your account, web addresses, and the names and folders of
> your programs. Send it only to somebody you trust, and never put it in a public issue.

To keep more memory, press Windows + R, open `sysdm.cpl`, then **Advanced**, **Startup and Recovery**, **Settings**.
The larger kinds go to `C:\Windows\MEMORY.DMP`, and can take more than 1 GB. The installer only makes the first choice.

The screen can stay at "100% complete". The dump is finished then, so turn the computer off and on.

### Get your files out

Linux can read the disk, even when Windows doesn't start. In the lab, a small Linux copies the files for you.
This example takes the documents of the account `lab`.

1. Shut the VM down.
2. Make a second disk file. It keeps every change, so the real disk stays as it is.

   ```sh
   qemu-img create -f qcow2 -F qcow2 -b "$PWD/.lab/runs/my-windows/disk.qcow2" .lab/rescue.qcow2
   ```

3. Write the small script that Linux runs.

   ```sh
   cat > .lab/rescue.sh <<'END'
   mount -t btrfs $WINDOWS /mnt || exit 1
   tar -cf /dev/vdb -C /mnt/Users/lab Documents
   END
   ```

4. Run it. The files end up in `rescue.tar`, which can hold 1 GB.

   ```sh
   tools/lab/linux-vm.sh .lab/rescue.qcow2 .lab/rescue.sh .lab/rescue.tar
   tar -xf .lab/rescue.tar
   ```

5. Delete `rescue.qcow2` before you start that Windows again.
