# WoB Manager

`wob-manager.exe` is the window for the tools of Windows on btrfs. It is written in
[Blood](https://github.com/anomalyco/blood). It holds no rules: it starts our programs, which must be in the same folder,
and shows the JSON lines that they print.

- **`cargo wob build manager`** makes `.lab/manager/WoB-Manager-Setup.exe`. It puts WoB Manager on a Windows that is on
  btrfs already. [Its page](../setup/README.md) says how.
- **`build.sh OUTDIR`** runs the tests of the window, and builds only that.
- **`icon.ico`** comes from `icon.svg`: make a picture of each size with `rsvg-convert`, then join them with ImageMagick.
- **`wob-manager.exe --demo SCENE light`** shows made-up data and changes nothing. `SCENE` is `home`, `snapshots`, `open`,
  `others`, `settings`, `share`, `virtual`, `grow`, `half`, `help`, `stopped`, `updates`, `offline`, `apps`, `problems`,
  `readonly`, `take`, `back`, `restart`, `delete`, `keep`, `deleting`, `error`, `empty` or `copy`. The last word is `light`
  or `dark`.
- **The names** are in one place each: the one that people see is in `shell.blood`, and the one of the file in `build.sh`.

## How it looks

| Home | When something needs you |
| :---: | :---: |
| <img src="../../docs/images/manager-home.png" width="400" alt="Home says that it found no problems, with a green check for each thing it looked at"> | <img src="../../docs/images/manager-needs-you.png" width="400" alt="Home says that 2 things need your attention: a drive where files can get lost, and a full C:"> |

| Before you try a snapshot | While you try it |
| :---: | :---: |
| <img src="../../docs/images/manager-go-back.png" width="400" alt="The question before you try a snapshot"> | <img src="../../docs/images/manager-in-snapshot.png" width="400" alt="Home asks if you keep this Windows or return"> |

| The automatic snapshots |
| :---: |
| <img src="../../docs/images/manager-snapshots.png" width="400" alt="Snapshots: how many daily, weekly and monthly ones stay, and each one below"> |

| The space on C:, and the drives that you share with Linux |
| :---: |
| <img src="../../docs/images/manager-drives.png" width="400" alt="Drives: how full C: is, how to make it bigger, and a button beside each Linux drive"> |

| How the last start went, and what to do when Windows doesn't start |
| :---: |
| <img src="../../docs/images/manager-help.png" width="400" alt="Help: how the last start went, three steps for a Windows that doesn't start, and a button that saves a report"> |

| Windows' text size at 100% and at 160% |
| :---: |
| <img src="../../docs/images/manager-text-size.png" width="800" alt="The page Help twice: at 160%, the text, the buttons and the window are larger"> |

The data in these pictures is made up.

## The design

It follows [Fluent, the design language of Windows 11](https://learn.microsoft.com/windows/apps/design/), with PowerToys as
the model.

- **`look.blood`:** the colours and the sizes of text. They follow Windows' theme, accent colour and contrast themes, also
  when these change while the window is open.
- **Text size:** all of the window grows with the text size of Windows' settings, up to 160%. Windows goes up to 225%, but
  the library of Blood stops there. On a small screen it grows less, so that the smallest window still fits. A change
  counts when the window opens again.
- **`controls.blood`:** the cards, buttons, menus and dialogs. A page draws nothing by itself.
- **The background:** Windows draws Mica behind the window, where the window itself is clear. Without a graphics card, or
  with transparency off, Windows draws one colour.
- **A green check on Home:** only for what was really looked at. `App.facts` in `home_page.blood` makes the list, and a fact
  that we could not read says so.
- **A risky question:** its title says what happens, and "Cancel" has the colour. `ask` in `snapshots_page.blood` draws it.
- **No message after a success:** the page shows the change. A screen reader still says it. An error stays in a bar until
  the user closes it.

## Add a page

A page is one file, such as `snapshots_page.blood`, with these parts:

- **a struct:** what the page knows.
- **`act`:** takes a click. It gives back the program that has to run now, as a `Work`, or nothing.
- **`hear`:** takes a line of a program. Every page hears every line.
- **`draw`:** draws the page, below its title.

Then add it in `shell.blood`: to `Page`, `Msg` and `App`, and with one line each in `act`, `hear`, `draw_page` and
`navigation`. Only one program runs at a time. All pages show it, and their other buttons are off until it ends.
Two things run beside the others: looking for updates, which can wait for the internet, and reading the logs of Windows,
which takes a few seconds.
