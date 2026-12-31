# Updates

`wob-update.exe` finds and installs new versions of Windows on btrfs. [WoB Manager](../manager) starts it. It answers in JSON:

```bat
wob-update check
wob-update check --now
wob-update install 0.2.0
wob-update import-key
wob-update restart
wob-update settings --check off
```

- **`check`** asks GitHub for the list of releases, at most once in 24 hours. `--now` asks at once. In between, it shows
  what the last check found.
- **`install`** takes a version that the last check found. It never installs one by itself.
- **`import-key`** takes the Secure Boot key of this PC into Windows, once. It looks on all disks for the folder where the
  Linux program [sbctl](https://github.com/Foxboron/sbctl) keeps it. `import-key FOLDER` takes `db.key` and `db.pem` from
  a folder of yours. With `--ask`, a window asks for that folder when it finds none.
- **It sends** a plain request, with the name "WoB Manager" and nothing about you or your computer.
- **`build.sh OUT.exe`** builds it. `WOB_VERSION=1.2.3` in front of it gives it that version. Without one, it finds nothing.

## Which release counts

The page of a release holds `update.json`, and its signature `update.json.minisig`. That signature is made with
[minisign](https://jedisct1.github.io/minisign/), and only the key in `src/key.rs` counts. The secret half of that key is
never on GitHub, so who takes over the project's page there can't make an update.

A build without a key asks nothing, and says that updates are not ready. Only the tests make one.

```json
{
  "product": "Windows on btrfs",
  "version": "0.2.0",
  "changes": ["Copying small files is faster."],
  "driver_needs": 0,
  "files": [{ "name": "btrfs.sys", "size": 1234567, "sha256": "..." }]
}
```

- **The version** must be the one of its page, and not older than the one that runs. So nobody can offer an old release again. The same
  version counts when an older driver runs. That is so after somebody puts a new WoB Manager on an older Windows.
- **The files** are `btrfs.sys`, `wob-manager.exe`, `wob-setup.exe`, `wob-snapshot.exe` and `wob-update.exe`. A release may
  hold more. This version leaves those alone.
- **`driver_needs`** says what the driver needs of the boot loader, one bit each. When the loader of this PC can't do that,
  nothing is installed. No driver needs anything yet.
- **The boot loader** is `loader.efi` and `btrfs.efi`. Both are in the release without a signature.

## How it installs one

1. **Download:** the files go to a folder where only an administrator can write. Each one must have the size and the
   checksum of the signed text. C: needs 5 GB of free space for this.
2. **Signature:** the new driver must have the same certificate as the one that runs, because Windows already accepts that
   one. The signature must also belong to this very file. Another certificate only counts with Secure Boot off and Windows
   in test mode. When Windows doesn't say, nothing is installed.
3. **Snapshot:** it takes "Before the update", and goes on only when that snapshot is whole and in the list.
4. **Boot loader:** with Secure Boot on, Windows signs both files with the imported key. The present loader becomes
   `loader-old.efi`, the older one that the boot menu offers after a failed start. All new files are first written beside
   the old ones, and `loader.efi` changes last. Without the key, the update stops here, and nothing changed.
5. **Driver:** `btrfs-0.2.0.sys` goes beside the driver that runs now. Then one value in the registry names the new one.
   For the way back by hand, `btrfs-update.sha256` and `PreviousImagePath` name the driver that ran before. Until the
   restart, the key `HKLM\SOFTWARE\btrfs-driver-update` stops a second driver update, also one by hand.
6. **Programs:** Windows puts them in their place at its next start.

Each new file is saved by itself before the registry names it. Only the registry decides what starts, and one flush saves
both of the last steps. So after a power cut, Windows starts with the old driver or with the new one. When only the driver
is new, the version is offered again.

**The imported key** must be one that the firmware trusts, and has to fit its certificate. Windows keeps it for administrators
only, and doesn't give it out again. Any program that runs as administrator can sign with it.

**When Windows does not start with the new driver:** choose Snapshots in the boot menu, then "Before the update". In WoB
Manager, "Keep this Windows" makes it the normal one. A snapshot is no backup, so have one of your files.
