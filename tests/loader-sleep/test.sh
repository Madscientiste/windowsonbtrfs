#!/usr/bin/env bash
# Checks how the boot loader judges the disk of a hibernated Windows, on Linux, with a small btrfs disk and a stand-in
# for the firmware. Any change and any doubt must stop the wake, also a change that only is in Linux's log.
# Usage: tests/loader-sleep/test.sh     (after the first build of the boot loader)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
SRC="$ROOT/system/bootloader/src"
EFI="$LAB/cache/gnu-efi-4.0.4/inc"
[ -d "$EFI" ] || die "the boot loader's sources are missing: run system/bootloader/build.sh once"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

truncate -s 256M "$TMP/disk"
mkfs.btrfs -q "$TMP/disk"
flags=(-g -O1 -fshort-wchar "-fsanitize=address,undefined" -fno-sanitize=alignment -isystem "$EFI" -isystem "$EFI/x86_64" "-I$SRC")
gcc "${flags[@]}" -c "$SRC/btrfs/crc32c.c" -o "$TMP/crc32c.o"
g++ -std=c++20 "${flags[@]}" -Wall -Wextra -Wno-address-of-packed-member "$HERE/main.cpp" "$SRC/start/sleepnote.cpp" \
    "$TMP/crc32c.o" -o "$TMP/test"
"$TMP/test" "$TMP/disk"
