# The setup of WoB Manager

`WoB-Manager-Setup.exe` puts [WoB Manager](../manager) on a Windows that is on btrfs already. It is one file, for a download.
Open it, and accept the question of Windows. It then does this:

1. **Checks:** this Windows has a btrfs driver, no newer WoB Manager is there, and WoB Manager is closed.
2. **Files:** the programs and their licences go to `C:\Program Files\Windows on btrfs`. Only administrators can write there.
3. **Windows:** WoB Manager gets a line in the Start menu and in the list of installed apps. The first time, the daily
   snapshots go on.
4. **Opens** WoB Manager.

Open it again to repair WoB Manager, or to bring a newer version. Your settings stay.

**To remove it:** Settings, Apps, Installed apps, "WoB Manager". Your snapshots stay, and so do your settings and
the btrfs driver.

**Windows may warn you** that it does not know this file, because the file has no paid certificate. Only go on when you got
it from the page of a release.

## For developers

- **`cargo wob build manager`** builds it, with everything that goes inside.
- **It runs no script.** Everybody can write in a folder of downloads, so Windows' own libraries always come from System32.
- **`wob-setup.exe`** is the same program without the files. It stays on the PC, to remove WoB Manager.
- **`--quiet`** asks and shows nothing. The exit code is 0 when it worked.
- **`--remove`** removes WoB Manager.
- **Any other argument** is refused, and changes nothing.
- **`--register`** only does step 3. [The USB stick](../installer) puts the files in their place, and Windows runs this at the
  first sign-in.
