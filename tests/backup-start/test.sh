#!/usr/bin/env bash
# Picks "backup start" in the boot menu. Our own loader must start Windows, without Microsoft's. Windows must know the
# maker, the model and the BIOS version of the computer. It must also start from a partition, because a driver without a
# disk device of its own can't start from btrfs(ID).
# Usage: tests/backup-start/test.sh VM      (a VM from tests/install/test.sh)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-backup-start}"
grep -q '^\[Backup\]' "$LAB/vms/$VM/freeldr.ini" || die "$VM has no backup entry in its menu"
mkdir -p "$RUN"
ID=12345678-1234-4321-8765-123456789abc
export QEMU_ARGS="${QEMU_ARGS:-} -smbios type=0,vendor=LabBios,version=Bios-1.23 -smbios type=1,manufacturer=LabMaker,product=LabModel,uuid=$ID -smbios type=2,product=LabBoard"
RUN_TIMEOUT="${RUN_TIMEOUT:-12m}" RUN_DIR="$RUN" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 &
pid=$!
python3 "$HERE/../snapshot/keys.py" "$RUN" "$RUN/menu" down ret
wait "$pid" || die "FAIL: Windows did not start, see $RUN/vm.log"
cat "$RUN/out/results.txt"
tr -d '\0\r' <"$RUN/serial.log" >"$RUN/serial.txt"
! grep -aq '^LOADER-START' "$RUN/serial.txt" || die "FAIL: Microsoft's loader was used, see $RUN/serial.txt"
if [ -f "$LAB/vms/$VM/secure-boot" ]; then
    grep -aq '^LOADER-SIGNATURES checked' "$RUN/serial.txt" || die "FAIL: our loader checked no signature, see $RUN/serial.txt"
fi
for line in 'registry: LabMaker LabModel Bios-1.23 LabBoard' 'programs: LabMaker LabModel Bios-1.23 LabBoard' \
    'started from: multi(0)disk(0)rdisk(0)partition([1-9][0-9]*)' \
    'BIOS version: BOCHS  - 1 Bios-1.23 .* - [0-9A-F]*' 'table: [1-9][0-9]* bytes, version [23]\.[0-9]*'; do
    grep -q "^$line.\$" "$RUN/out/results.txt" || die "FAIL: Windows did not say \"$line\""
done
grep -q "^computer ID: {$ID}" "$RUN/out/results.txt" || die "FAIL: Windows does not know the computer's own ID"
echo "PASS: the backup entry starts Windows with our own loader"
