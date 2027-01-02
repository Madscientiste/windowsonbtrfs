# Making a release

This page is for the maintainer, and it is a draft: nobody has made a release with files yet. A release holds the setup
file of WoB Manager, and the driver and programs that it installs. WoB Manager only takes what the maintainer signed.

**The key exists.** Its public half is in `apps/updater/src/key.rs`. [`tools/release.sh`](../tools/release.sh) refuses a
release that another key signed, and so does WoB Manager. The next part is only for the day that a new key is needed.

## Make the key, once

You need [minisign](https://jedisct1.github.io/minisign/) 2.0 or newer.

1. **Make it:** `minisign -G -E -p wob.pub -s wob.key`. It asks for a password. Take a long one, and keep it in your
   password manager. `-E` makes a classic key. Without it, minisign makes a newer kind, which WoB Manager can't read.
2. **Keep a second copy of `wob.key`** on something that is not connected to a computer. Without this file, no computer takes an update ever again.
3. **Keep it off GitHub**, and out of every folder that is sent to a cloud.
4. **Give the project the public half:** the second line of `wob.pub` starts with `RW`. If it doesn't,
   start again with `-E`. Put that line in `apps/updater/src/key.rs`, after `None =>`, in place of the old one. Open a pull
   request with nothing else.

If somebody else gets `wob.key` and its password, make a new one. Computers with the old key don't take the new one by
themselves. Their users have to download the new setup file and open it.

## The certificate of the driver

With Secure Boot on, a computer only starts a driver with a certificate that it knows. So each release has to use the
same one, or WoB Manager refuses the update. `tools/release-files.sh` holds the checksum of that certificate, and stops on
a computer that has another one. Its secret half is `.lab/cache/test-signing/key.pem` on the computer that builds. **Keep a
copy of it**, as you do with the key: when it is lost, no computer with Secure Boot takes an update again.

## Make a release

Run the same command three times. It stops where you have to do something.

1. **`tools/release.sh minor`** shows what is new, and writes the list of changes. Make those lines plain: people read
   them in WoB Manager. "Keep the time of a file" is better than "preserve mtime in rename path".
2. **`tools/release.sh minor`** builds all files, and shows the command that signs them. Only one small file needs your
   key, `update.json`. So the key can stay on another computer: copy that file there, and bring `update.json.minisig` back.
3. **`tools/release.sh minor`** checks the files and the signature. It asks before the tag goes to GitHub. Then it makes a
   page that nobody sees, and asks again before it shows that page to everyone.

Before the second yes, WoB Manager does not see the release. Before the first one, nothing left your computer.

**When a driver needs something new of the boot loader,** release that boot loader first, and the driver in a later release. An
update keeps the boot loader from before as the older one of the boot menu. That one must be able to start the new driver too.

**Try it first:** `tests/first-release/test.sh VM` does the same in a virtual machine, with a throwaway key.

**Measure the speed of each version,** so that nobody gets a slower one without knowing it:

1. **Before the release:** `tests/benchmark/test.sh` compares NTFS and btrfs in virtual machines.
2. **After the update of a real computer:** run `tests/benchmark/real-computer.ps1` twice, plugged in and with no big program
   open. Compare the file that it saves with the one of the version before:
   [how to do it](../tests/benchmark/README.md#measure-your-computer).
3. **Write the numbers** in [the speed page](../tests/benchmark/README.md), with the version, the model of the disk and what
   else was different. Keep the real computer and the virtual machine apart. `tests/benchmark/chart.py` draws the two charts.
