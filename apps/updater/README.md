# Updates

`wob-update.exe` finds and installs new versions of Windows on btrfs. [WoB Manager](../manager) starts it. It answers in JSON:

```bat
wob-update check
wob-update check --now
wob-update install 0.2.0
wob-update import-key
wob-update hypervisor on
wob-update hypervisor off
wob-update share on 0b1c...
wob-update share off 0b1c...
wob-update repair-store-apps
wob-update restart
wob-update settings --check off
```

- **`check`** asks GitHub for the list of releases, at most once in 24 hours. `--now` asks at once. In between, it shows
  what the last check found.
- **`install`** takes a version that the last check found. It never installs one by itself.
- **`import-key`** takes the Secure Boot key of this PC into Windows, once. It looks on all disks for the folder where the
  Linux program [sbctl](https://github.com/Foxboron/sbctl) keeps it. `import-key FOLDER` takes `db.key` and `db.pem` from
  a folder of yours. With `--ask`, a window asks for that folder when it finds none.
- **`hypervisor`** lets Docker, WSL 2 and memory integrity work with Secure Boot on. [The part below](#the-hypervisor-with-secure-boot-on)
  says how.
- **`share`** lets Windows write to a btrfs drive that Linux protects, or only read it again. While a program uses the
  drive, that waits for a restart of Windows, and `on` in the answer stays as it is now.
  [The guide](../../docs/features/shared-drive.md) says how.
- **`repair-store-apps`** repairs the Store apps that [an older driver left damaged](../../system/driver/store-apps.md#packages-installed-with-an-older-driver).
  `check` without `--now` first says how many there are.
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
- **The files** are `btrfs.sys`, `wob-manager.exe`, `wob-setup.exe`, `wob-snapshot.exe` and `wob-update.exe`. A newer
  one also has `wob-logs.exe` and `wob-resize.exe`. A release may hold more. This version leaves those alone.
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
   It also adds the driver's [name for packaged apps](../../system/driver/store-apps.md#why-the-driver-calls-itself-csvfs),
   when that one is missing.
6. **Programs:** Windows puts them in their place at its next start.

**Programs that an older updater left out:** up to version 0.5.0, `wob-update.exe` doesn't know `wob-logs.exe` and
`wob-resize.exe`. So after such an update, the first `check` downloads them. With the daily check off, only
`check --now` does. They must have the checksum of the signed text too. They need no restart, because nothing runs them
yet. Without internet, each later `check` tries again.

Each new file is saved by itself before the registry names it. Only the registry decides what starts, and one flush saves
both of the last steps. So after a power cut, Windows starts with the old driver or with the new one. When only the driver
is new, the version is offered again.

**The boot partition** is the one with our boot loader, on the disk that Windows was started from. When more than one has it,
it is the one that Windows names as its own. When Windows names none of them, or none has it, nothing is installed.

**The fallback:** the firmware starts `EFI\Boot\bootx64.efi` when it lost its boot list. The installer puts our boot loader there
too. When WoB Manager opens after an update and its restart, `check` copies the boot loader that just worked to that place. It only
replaces an older one of ours, never one of Microsoft or Linux. A fallback from v0.1.0 also stays as it is: that version doesn't
tell Windows that it ran, so `check` can't know which of the two worked. With too little room, nothing changes.

**The imported key** must be one that the firmware trusts, and has to fit its certificate. Windows keeps it for administrators
only, and doesn't give it out again. Any program that runs as administrator can sign with it.

**When Windows does not start with the new driver:** choose Snapshots in the boot menu, then "Before the update". In WoB
Manager, "Keep this Windows" makes it the normal one. A snapshot is no backup, so have one of your files.

## The hypervisor with Secure Boot on

Docker, WSL 2 and memory integrity need the hypervisor of Windows. Windows only starts it when Microsoft's boot loader
starts Windows. With Secure Boot on, that loader refuses our driver, so our own loader starts Windows, without a hypervisor.
`wob-update hypervisor on` changes that. It doesn't turn on Docker, WSL 2 or memory integrity themselves.

**It needs** Secure Boot on, an edition other than Home, and a boot loader that can do this. It also needs the platform key,
the first of your own Secure Boot keys. It looks for `PK.key` and `PK.pem` where sbctl keeps them, on all disks.
`wob-update hypervisor on FOLDER` takes them from a folder of yours. Windows never keeps this key.

1. **Snapshot:** it takes "Before the hypervisor".
2. **Policy:** a file on the boot partition that says which drivers Windows accepts. It holds what Windows accepts anyway, and
   the certificate of our driver. Windows' own tools make it, and the platform key signs it.
3. **Registry:** Windows has a value that says whether it accepts such a policy, and protects it while it runs. So this
   changes a copy of the registry file `SYSTEM`, and Windows starts with that copy. The copy also turns off Smart App Control,
   which refuses our driver.

**Restart at once.** What Windows or an installer writes in `SYSTEM` between step 3 and the restart is lost, such as a new
driver.

**When it stops halfway,** also by a power cut, Windows starts as before. The boot loader looks at the value first, and
starts a Windows that doesn't accept the policy by itself. So a snapshot from before starts too, without a hypervisor.

**`hypervisor off`** removes the policy file. After a restart, our own loader starts Windows again. Smart App Control stays off.

**Good to know:**

- **Smart App Control:** when you turn it on again while the hypervisor is on, Windows stops at its next start. "Backup start"
  in the boot menu still works.
- **Drivers of others:** Windows then only accepts those that Microsoft signed, and ours. That also counts for another Windows
  on this PC.

`settings` says how it is now:

- **`hypervisor`:** "off", "restart" when a change waits for one, "on", or "no" when this PC can't do it.
- **`hypervisor_why`:** a sentence that says why not.
- **`smart_app_control`:** true when it is on or in its trial.
