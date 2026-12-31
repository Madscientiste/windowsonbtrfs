#!/usr/bin/env bash
# Runs our boot loader's own start on Linux, with the boot files of a VM's disk. The compiler's sanitizers watch each
# memory access. It goes up to the point where the loader needs the real processor.
# Usage: tests/loader-memory/test.sh DISK.qcow2
#   DISK: the disk of a lab VM with Windows on btrfs. The VM must be off.
# FILES=FOLDER takes the files from a folder that holds Windows/System32 instead, for example those of a laptop.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2 && exit 1; }

mkdir "$TMP/build" "$TMP/files"
"$HERE/build.sh" "$TMP/build"
if [ -z "${FILES:-}" ]; then
    FILES="$TMP/files"
    "$ROOT/tools/lab/check-disk.sh" "${1:?usage: test.sh DISK.qcow2}" btrfs restore -i -c --path-regex \
        '^/(|Windows(|/System32(|/drivers(|/[^/]*\.sys|/wd(|/.*))|/config(|/SYSTEM)|/DriverStore(|/FileRepository(|/[^/]*(|/[^/]*\.sys)))|/ntoskrnl\.exe|/[^/]*\.sys|/(apisetschema|bootvid|ci|hal|kd[^/]*|mcupdate_[^/]*|pshed|symcryptk)\.dll)))$' \
        {} "$FILES" >/dev/null
fi

# Nothing may depend on what the memory held before, so both runs must print the same.
for garbage in 165 90; do
    ASAN_OPTIONS=detect_leaks=0 UBSAN_OPTIONS=halt_on_error=1 timeout 60 \
        "$TMP/build/test" "$FILES" "$garbage" >"$TMP/$garbage.txt" 2>"$TMP/$garbage-error.txt" ||
        fail "the loader stopped"$'\n'"$(tail -5 "$TMP/$garbage.txt")"$'\n'"$(grep -m1 -A6 'ERROR\|runtime error' "$TMP/$garbage-error.txt")"
done
diff "$TMP/165.txt" "$TMP/90.txt" || fail "the loader used memory that it never set"
loaded="$(grep -c '^Loaded ' "$TMP/165.txt")"
[ "$loaded" -ge 50 ] || fail "only $loaded files were loaded"
# This driver has the table that the loader once read past the end.
grep -q '^step: linking .*, btrfs' "$TMP/165.txt" || fail "our btrfs driver was not linked"

# A good table about the computer passes, and the loader says so when it is damaged.
! grep 'Windows will not know the model' "$TMP/165.txt" || fail "the loader refused a good table about the computer"

# This firmware's root of the ACPI tables has version 1. Windows gets the newer list for each version above 0.
grep -qi '^ACPI table at .*222000$' "$TMP/165.txt" || fail "the loader gave Windows no ACPI tables, or the old list"

# The loader tells Windows about Secure Boot, except when the kernel looks for it elsewhere: then it prints a line.
# With the registry value missing, it prints nothing. For this, the kernel loses that instruction, as in older ones.
unsupported='Windows will call Secure Boot unsupported'
code='\x8b\x4b\x3c\x48\x81\xc1'
! LC_ALL=C grep -qaP "$code\x88" "$FILES/Windows/System32/ntoskrnl.exe" || ! grep -q "$unsupported" "$TMP/165.txt" ||
    fail "a kernel that the loader knows was not told about Secure Boot"
cp -Rs "$(realpath "$FILES")" "$TMP/other"
cd "$TMP/other/Windows/System32"
# change FILE FROM TO: changes these bytes in a copy of the file.
change() { LC_ALL=C sed "s/$2/$3/" "$(readlink "$1")" >"$TMP/new" && mv "$TMP/new" "$1"; }
start() { ASAN_OPTIONS=detect_leaks=0 timeout 60 "$TMP/build/test" "$TMP/other" 90 "$gap" cut 2>/dev/null || true; }
change ntoskrnl.exe "$code" "${code%1}0"
# After a restart, the memory between two sections can still hold code of a kernel that reads it at 0x88.
gap="$(python3 -I - ntoskrnl.exe <<'P'
import struct, sys
data = open(sys.argv[1], "rb").read()
head = struct.unpack_from("<I", data, 60)[0]
count, optional = struct.unpack_from("<H12xH", data, head + 6)
sections = [struct.unpack_from("<II", data, head + 32 + optional + 40 * i) for i in range(count)]
print(next(place + size for size, place in sections if (place + size) % 4096 in range(1, 4076)))
P
)"
if LC_ALL=C grep -qa CustomKernelSignerLockedEnabled config/SYSTEM; then
    start | grep "$unsupported" || fail "the loader missed the registry value, or took code that is not in the kernel"
    change config/SYSTEM CustomKernelSignerLockedEnabled XustomKernelSignerLockedEnabled
fi
start >"$TMP/missing.txt"
grep -q '^COMPLETE' "$TMP/missing.txt" || fail "the loader stopped with a changed registry"
grep -q 'Windows will not know the model' "$TMP/missing.txt" || fail "the loader passed a damaged table about the computer"
! grep "$unsupported" "$TMP/missing.txt" || fail "the loader did not see that the registry value is missing"
echo "PASS: $loaded files loaded and linked"
