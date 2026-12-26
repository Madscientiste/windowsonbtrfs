#!/usr/bin/env bash
# Data-drive test: Linux makes a btrfs disk, a Windows VM with WinBtrfs reads it and writes
# to it, then Linux checks the disk and every file's hash.
# Usage: lab/tests/data-drive/test.sh [VM]   (VM defaults to win11)
# Result: .lab/runs/<time>-<VM>-data-drive/report.md
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../env.sh"
VM="${1:-win11}"
RUN="$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-data-drive"
WINBTRFS="$LAB/cache/winbtrfs/x"
use_btrfs_progs
if [ ! -f "$WINBTRFS/btrfs.inf" ]; then
    fetch https://github.com/maharmstone/btrfs/releases/download/v1.10/btrfs-1.10.zip \
        82303494b4fd4c23ad7c6fd69a886cb1a317a0293ee6e283b7c009117133b0c3 "$LAB/cache/winbtrfs/btrfs-1.10.zip"
    python3 -I -m zipfile -e "$LAB/cache/winbtrfs/btrfs-1.10.zip" "$WINBTRFS"
fi
mkdir -p "$RUN/root" "$RUN/job/winbtrfs"

echo "[1/4] Making the btrfs disk (8 GiB, zstd, label LABBTRFS)"
python3 -I "$HERE/make-seed.py" "$RUN/root/seed" >"$RUN/seed.sha256"
truncate -s 8G "$RUN/btrfs.img"
mkfs.btrfs -q -L LABBTRFS --compress zstd --rootdir "$RUN/root" "$RUN/btrfs.img"
btrfs inspect-internal dump-tree -t 5 "$RUN/btrfs.img" | grep -c 'compression [1-3]' >"$RUN/compressed-before.txt" || true

echo "[2/4] Packing the job"
cp "$HERE/job/run.ps1" "$RUN/job/"
cp "$WINBTRFS"/btrfs.inf "$WINBTRFS"/btrfs-vol.inf "$WINBTRFS"/btrfs.cat "$RUN/job/winbtrfs/"
cp -r "$WINBTRFS/amd64" "$RUN/job/winbtrfs/"

echo "[3/4] Running it in the $VM VM"
RUN_DIR="$RUN/vm" "$ROOT/lab/vm.sh" run "$VM" "$RUN/job" "$RUN/btrfs.img" || echo "the VM run failed; checking what is there"

echo "[4/4] Checking the disk from Linux"
"$HERE/verify.sh" "$RUN"
