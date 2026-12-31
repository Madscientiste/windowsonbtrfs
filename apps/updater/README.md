# Updates

`wob-update.exe` finds and installs new versions of Windows on btrfs. [WoB Manager](../manager) starts it. It answers in JSON:

```bat
wob-update check
wob-update check --now
wob-update install 0.2.0
wob-update settings --check off
```

- **`check`** asks GitHub for the list of releases, at most once in 24 hours. `--now` asks at once. In between, it shows
  what the last check found.
- **`install`** takes a version that the last check found. It never installs one by itself.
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
  nothing is installed. No driver needs anything yet, and an update leaves the boot loader as it is.
