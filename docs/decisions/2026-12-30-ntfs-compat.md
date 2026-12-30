# One folder for what only NTFS has

Approved by Shaade on 30 December 2026.

## The problem

Windows and some programs expect things that btrfs doesn't have. One example is the change journal, a list of the
files that changed. Our driver answers a part of them today, but that code sits between the rest. `windows/usn.c`
answers for the journal, `files/txf.c` holds the transactions, and `windows/name-policy.c` picks the name "NTFS" or
"Btrfs". So it isn't clear which code is btrfs, which is Windows, and which only plays NTFS.

## The options

- **As today:** each piece lives beside the code that needed it first.
- **A complete NTFS on top of btrfs:** every program is happy, but it is far more code, and most of it helps nobody.
- **One folder with the pieces that somebody needs.**

## The choice

One folder, `ntfs-compat`, in the Windows part of the driver.

1. **The core never knows NTFS.** The word doesn't appear in it.
2. **Only for a real need.** A piece comes in when Windows or a real program needs it, and its test names that program.
3. **Linux still reads the disk.** What the folder stores is a normal file or attribute that Linux can ignore.

**Named streams stay outside.** So do rights and reparse points, which are links and similar marks. Every file that
Windows opens needs them.

## What a program hears when it asks

There are two questions, and many programs only ask the second one.

- **"What can you do?"** Windows has a list of features for this, such as named streams or a change journal. We
  may say yes to what works. This is the right question for a program to ask.
- **"What is your name?"** The answer is "Btrfs". A Windows part on [our list](../ntfs-checks.md) hears "NTFS", because
  it compares the name and then works the same way.

**A new name on the list needs proof first:** what the program does after it hears "NTFS". A backup or repair tool that
hears it may read or write NTFS structures on the disk. That can damage files.

32-bit programs all hear "NTFS" today, without such proof. That stays an open risk.
