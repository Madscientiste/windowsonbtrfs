# The test lab

Windows VMs in QEMU on the laptop, for testing btrfs on Windows. Nothing needs root, and
no VM can reach the network: each one has a virtual network card with outside access cut
off (`restrict=on`).

Large files live in `.lab/`, which git ignores. That folder has copy-on-write turned off
(`chattr +C`), because VM disks on btrfs are slow with it on.

## The three steps

**1. Build an install ISO.** `lab/fetch-windows.sh 11` (or `10`) reads Microsoft's Windows
Update catalogue and downloads the Pro image. It checks the image's hash, then builds
`.lab/iso/win11.iso`. The browser download page can't be used by scripts any more.

**2. Install a base VM.** `lab/vm.sh install win11 .lab/iso/win11.iso` installs Windows
with no questions asked. It uses `lab/answer/autounattend.xml`: local account `lab`,
password `lab`, French keyboard, English menus. At the first logon, `firstlogon.ps1`
turns off Fast Startup and installs the job runner, then shuts down. The base disk is
made read-only after that.

**3. Run a test.** `lab/vm.sh run win11 JOBDIR [DISK...]` boots a throwaway copy of the
base VM. It only stores the changes on top of the base disk. The job travels on a small
FAT32 disk labelled `LABJOB`. At each logon, the runner runs `job\run.ps1`, saves its
output in `out\`, and shuts down. A job asks for a reboot by creating `job\reboot`. After
the VM stops, `out\` is copied to the run folder in `.lab/runs/`.

## Watching a VM

Every VM shows its screen over VNC on `127.0.0.1:5901`. Open it with Remmina or
`gvncviewer 127.0.0.1:1`. `lab/vm.sh shot DIR out.png` saves a screenshot without a
viewer.

## Tests

- **`tests/data-drive/test.sh`:** Linux makes an 8 GiB btrfs disk with zstd compression
  and 212 seed files. Windows installs WinBtrfs 1.10, reads the seed files, then writes,
  renames, deletes, links and snapshots files. Linux then runs `btrfs check` with data
  checksums and reads every file back with `btrfs restore`. The report is `report.md` in
  the run folder.
