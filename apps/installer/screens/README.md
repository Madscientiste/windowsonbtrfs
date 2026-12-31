# The screens of the USB stick

What a person sees on the USB stick that installs Windows on btrfs. It runs in WinPE, the small Windows that
Microsoft's installer also starts from.

**Install is real.** The page lists the computer's disks and starts `wob-install.exe`, the program in the
parent folder, `apps/installer`. It only installs into free space, so it never erases a
partition. Deleting a Windows and loading a driver wait for that program.

**Recover is not.** `stick.exe --demo` shows those pages, and the whole design, with made-up disks.

To put it on a stick, copy `stick.exe`, its two fonts, `start.cmd` and the folder `licences` to the `wob` folder.

- `build.sh OUTDIR` builds `stick.exe`, and puts its two fonts and the licence texts beside it.
- `stick.exe --check` lists the computer's real disks, for reading only, and times the drawing.
- `icons.py FOLDER` writes `src/icons.blood` from Microsoft's Fluent System Icons (MIT license).

It is written in [Blood](https://github.com/anomalyco/blood), a young language.
Blood's Windows support is experimental, so `build.sh` uses one fixed version. WinPE has no Direct3D, which
Blood's own UI library needs. The program draws with GDI+ instead, which WinPE has.
