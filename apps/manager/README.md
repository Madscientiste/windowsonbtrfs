# WoB Manager

`wob-manager.exe` is the window for the tools of Windows on btrfs. It is written in
[Blood](https://github.com/anomalyco/blood). It holds no rules: it starts our programs, which must be in the same folder,
and shows the JSON lines that they print.

- **`cargo wob build manager`** makes the folder `.lab/manager`, with both programs, their licences and `setup.ps1`.
- **`setup.ps1`** puts that folder in `C:\Program Files\Windows on btrfs`, adds "WoB Manager" to the Start menu, and turns
  the daily snapshots on. Run it as administrator on a Windows that is on btrfs already. Close WoB Manager before you run
  it again.
- **`build.sh OUTDIR`** runs the tests of the window, and builds only that.
- **`icon.ico`** comes from `icon.svg`: make a picture of each size with `rsvg-convert`, then join them with ImageMagick.
- **`wob-manager.exe --demo`** shows made-up data and changes nothing. Add `empty`, `copy`, `settings`, `take`, `delete`,
  `deleting` or `error` to open that page.
- **The names** are in one place each: the one that people see is in `shell.blood`, and the one of the file in `build.sh`.

## Add a page

A page is one file, such as `settings_page.blood`, with these parts:

- **a struct:** what the page knows.
- **`act`:** takes a click. It gives back the program that has to run now, as a `Work`, or nothing.
- **`hear`:** takes a line of a program. Every page hears every line.
- **`draw`:** draws the page. It calls `a.status` below its title, for the running program and the last message.

Then add it in `shell.blood`: to `Page`, `Msg` and `App`, and with one line each in `act`, `hear`, `draw` and `navigation`.
Only one program runs at a time. All pages show it, and their other buttons are off until it ends.
