#!/usr/bin/env bash
# Makes the index blocks for the tests: from small disks of mkfs.btrfs, one for each kind of checksum.
# A name is KIND-LEVEL-ADDRESS.bin. The address comes from "btrfs inspect-internal", not from the block.
# Usage: crates/btrfs-format/tests/blocks/make.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../../../tools/lab/env.sh"
use_btrfs_progs
TMP="$(mktemp -d)"
trap 'rm -rf "${TMP:?}"' EXIT
mkdir "$TMP/files"
for i in {1..60}; do echo "text $i" >"$TMP/files/a file with number $i.txt"; done
rm -f "${HERE:?}"/*.bin
for kind in crc32c xxhash sha256 blake2; do
    disk="$TMP/$kind.raw"
    truncate -s 128M "$disk"
    mkfs.btrfs -q -n 4096 -m single --csum "$kind" -U 6b1f0c5a-2d3e-4f60-8192-a3b4c5d6e7f8 --rootdir "$TMP/files" "$disk"
    btrfs inspect-internal dump-tree -t 5 "$disk" >"$TMP/tree.txt"
    for level in leaf node; do
        address="$(awk -v what="$level" '$1 == what { print $2; exit }' "$TMP/tree.txt")"
        python3 -I - "$disk" "$address" "$HERE/$kind-$level-$address.bin" <<'PY'
import sys

disk, address, out = sys.argv[1], int(sys.argv[2]), sys.argv[3]
data = open(disk, "rb").read()
fsid = data[0x10000 + 32 : 0x10000 + 48]
wanted = fsid + address.to_bytes(8, "little")
[block] = [data[at : at + 4096] for at in range(0, len(data), 4096) if data[at + 32 : at + 56] == wanted]
open(out, "wb").write(block)
PY
    done
done
