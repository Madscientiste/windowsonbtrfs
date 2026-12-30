#!/usr/bin/env bash
# Core checks test: the Rust part of the driver checks each index block (a btrfs tree node or leaf) beside the C code.
# On C:, Rust must have checked many blocks and refused none. A second disk has one block with a wrong file system id,
# which the C code never looks at. Windows must read all its files, and the driver must report that block.
# Usage: tests/core-checks/test.sh VM   (a VM on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-core-checks}"
mkdir -p "$RUN/files"
trap '[ -n "${KEEP:-}" ] || rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm" "$RUN/files" "$RUN"/*.raw' EXIT

use_btrfs_progs
for n in {1..300}; do echo "text $n" >"$RUN/files/file $n.txt"; done
truncate -s 254M "$RUN/part.raw"
mkfs.btrfs -q -L COREDATA -m single --rootdir "$RUN/files" "$RUN/part.raw"
btrfs inspect-internal dump-tree -t 5 "$RUN/part.raw" >"$RUN/tree.txt"
address="$(awk '$1 == "leaf" { print $2; exit }' "$RUN/tree.txt")"
python3 -I "$HERE/damage.py" "$RUN/part.raw" "$address"
truncate -s 256M "$RUN/disk.raw"
printf 'label: gpt\nstart=2048, size=520192, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\n' | sfdisk --quiet "$RUN/disk.raw"
dd if="$RUN/part.raw" of="$RUN/disk.raw" bs=1M seek=1 conv=notrunc,sparse status=none

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" "$RUN/disk.raw" >"$RUN/vm.log" 2>&1 ||
    die "FAIL: the VM did not finish, see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" >"$RUN/results.txt"
cat "$RUN/results.txt"
read -r checked refused < <(sed -n 's/^C: files [0-9]* checked \([0-9]*\) refused \([0-9]*\) .*/\1 \2/p' "$RUN/results.txt")
[ "$checked" -ge 1000 ] || die "FAIL: Rust checked only $checked index blocks of C:"
[ "$refused" = 0 ] || die "FAIL: Rust and C do not agree about C:"
grep -qE "^DAMAGED files 300 checked [0-9]+ refused [1-9][0-9]* last $address wrong file system id$" "$RUN/results.txt" ||
    die "FAIL: the damaged block at $address was not reported, or a file could not be read"
echo "PASS: Rust checked $checked index blocks of C:, and reported the damaged one"
