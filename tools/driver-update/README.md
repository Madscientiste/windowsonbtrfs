# Update the driver of an installed Windows

These two scripts give a Windows on btrfs another build of the driver, and take it back. The boot loader doesn't change.

**Your disk is at risk.** The driver writes to `C:`. Make a backup on another disk first, and try the same file in a VM with
[the test](../../tests/README.md#what-each-test-does) `driver-update`.

## Make the update

An update is one folder with four files:

```sh
system/driver/build.sh
mkdir my-update
cp tools/driver-update/*.ps1 tools/driver-update/*.sh .lab/winbtrfs/btrfs.sys my-update/
(cd my-update && sha256sum btrfs.sys >SHA256SUMS)
```

The driver must have the same signature as the one that Windows uses now. Two builds from the same computer have that.

## Install it

1. Copy the folder to the Windows. Keep a copy where your Linux can read it, for [the way back from Linux](#from-linux).
2. Open PowerShell as administrator in that folder, and run:

   ```powershell
   powershell -ExecutionPolicy Bypass -File update.ps1
   ```

3. When it says `Done`, restart. When it says `STOPPED`, it did not install this driver.

Each update needs a restart before the next one. So the way back is always a driver that Windows has started with.

With `-From` and the checksum of a driver, the script stops when Windows uses another one. That is for an update that was only
tested on one driver.

## The way back

The old driver stays in `C:\Windows\System32\drivers`, under its own name.

### From Windows

In the same folder, as administrator, then restart:

```powershell
powershell -ExecutionPolicy Bypass -File update.ps1 -Undo
```

### From Linux

Use this only when Windows doesn't start any more. Shut Windows down first: a hibernated session is lost.

```sh
sudo mount -t btrfs /dev/THE_WINDOWS_PARTITION /mnt
sudo sh back-from-linux.sh /mnt
sudo umount /mnt
```

The script only takes plain files in the folder of the drivers.

Windows then starts with the old driver, in the file of the new one. Run `update.ps1 -Undo` there, so that the name is right
again. Until then, `update.ps1` refuses to install the new driver.
