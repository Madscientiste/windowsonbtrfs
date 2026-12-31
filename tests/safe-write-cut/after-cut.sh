#!/usr/bin/env bash
# after-cut.sh DISK SAFE FOLDER ROUND: a real Linux replays the driver's log on a copy of the disk.
# It has to find the same safe writes as Windows.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
disk="$1" safe="$2" folder="$3" round="$4"
answer() {
    echo "$1"
    exit
}
check() { "$ROOT/tools/lab/check-disk.sh" "$@"; }
root="$(check "$disk" btrfs inspect-internal dump-super {} | awk '$1 == "log_root" { print $2 }')"
[ "$root" != 0 ] || answer "NOTE no log on the disk"
trap 'rm -f "$folder"/linux.*' EXIT
awk '$1 == "START" { if (to) print name, from, to; name = $2; from = $3; to = 0 } $1 == "ACK" { to = $3 } END { if (to) print name, from, to }' \
    <(sort -s -k2,2 "$safe") >"$folder/ranges.txt"
qemu-img create -q -f qcow2 -b "$(realpath "$disk")" -F qcow2 "$folder/linux.qcow2"
"$ROOT/tools/lab/linux-vm.sh" "$folder/linux.qcow2" "$HERE/linux.sh" "$folder/linux.out" >"$folder/linux-$round.txt" 2>&1 ||
    answer "FAIL Linux, see $folder/linux-$round.txt"
grep -aq '^LOG-REPLAYED' "$folder/linux-$round.txt" || answer "FAIL Linux did not replay the log, see $folder/linux-$round.txt"
python3 -I "$HERE/check.py" "$folder/linux.out" "$folder/ranges.txt" || answer "FAIL Linux lost or damaged a safe write"
check "$folder/linux.qcow2" >"$folder/check-$round.txt" 2>&1 || answer "FAIL btrfs check after Linux, see $folder/check-$round.txt"
echo "PASS Linux replayed the log and found every safe write"
