#!/usr/bin/env bash
# Make the first half of the driver policy in a Windows VM, once. system/driver/policy/make.sh needs it.
# Usage: tools/lab/policy-template.sh VM      (any base VM with Windows 11, also one on NTFS)
# Output: .lab/cache/policy/template.bin. It is made from a file of Windows, so don't share it.
set -euo pipefail
. "$(dirname "$0")/env.sh"
VM="${1:?usage: policy-template.sh VM}"
OUT="$LAB/cache/policy"
[ ! -f "$OUT/template.bin" ] || {
    echo "Already there: $OUT/template.bin"; exit 0
}
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-policy-template}"
mkdir -p "$OUT" "$RUN/job"
trap 'rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm"' EXIT
cp "$ROOT/system/driver/policy/template.ps1" "$RUN/job/run.ps1"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job"
cp "$RUN/vm/out/template.bin" "$OUT/template.bin.part"
mv "$OUT/template.bin.part" "$OUT/template.bin"
echo "Made $OUT/template.bin"
