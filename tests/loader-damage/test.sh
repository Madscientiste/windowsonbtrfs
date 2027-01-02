#!/usr/bin/env bash
# Runs the boot loader's btrfs reader on Linux, without a VM, on small disks that it damages in memory.
# One bad copy must not stop Windows. When no good copy is left, the reader must give an error, never wrong data.
# Usage: tests/loader-damage/test.sh     (after the first build of the boot loader)
# LOADER=DIR tests another copy of system/bootloader, to see the test fail without a fix.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
LOADER="${LOADER:-$ROOT/system/bootloader}"
EFI="$LAB/cache/gnu-efi-4.0.4/inc"
[ -d "$EFI" ] || die "the boot loader's sources are missing: run system/bootloader/build.sh once"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

# The reader brings its own C functions, so they get other names than the ones of Linux.
flags=(-g -O2 -include wchar.h -fshort-wchar -fno-builtin -fsanitize=address,undefined -fno-sanitize=alignment
    -fno-sanitize-recover=undefined -DHAVE_USE_MS_ABI "-I$EFI" "-I$EFI/x86_64" "-I$EFI/protocol"
    "-I$LOADER/libs" "-I$LOADER/src/btrfs")
for name in memcpy memmove memset memcmp strlen strcpy stpcpy wcslen; do
    names+=("-D$name=efi_$name")
done
mkdir "$TMP/o"
for f in "$LOADER"/src/btrfs/*.c "$LOADER"/libs/zlib/*.c "$LOADER"/libs/zstd/*.c "$LOADER/libs/xxhash.c"; do
    echo "$f"
done | xargs -P 8 -I{} sh -c 'f="$1"; out="$2"; shift 2; exec gcc "$@" -w -c "$f" -o "$out/$(basename "$f" .c).o"' \
    sh {} "$TMP/o" "${flags[@]}" "${names[@]}"
gcc "${flags[@]}" -Wall -Wextra -Wno-address-of-packed-member "$HERE/main.c" "$TMP"/o/*.o -o "$TMP/test"
export ASAN_OPTIONS=detect_leaks=0

echo "Two disks with 3000 files: one copy of the file data on the first, two on the second."
python3 -I - "$TMP/files" <<'PY'
import os, random, sys
top = sys.argv[1]
random.seed(1)
def write(name, data):
    os.makedirs(os.path.dirname(f"{top}/{name}"), exist_ok=True)
    with open(f"{top}/{name}", "wb") as f:
        f.write(data)
for i in range(3000):
    write(f"Windows/many/{i % 7}/a file with a rather long name, number {i}.txt", random.randbytes(random.choice([0, 9, 900, 5000])))
write("Windows/System32/marked.sys", b"".join(b"MARKED SECTOR %4d" % i + random.randbytes(4078) for i in range(40)) + b"end")
write("Windows/System32/text.dll", b"the same words again and again " * 40000)
write("Windows/System32/tiny.txt", b"the same words again and again " * 60)
write("Windows/System32/caf\u00e9 \u4e2d.sys", random.randbytes(300001))
with open(f"{top}/Windows/holes.bin", "wb") as f:
    f.write(b"start")
    f.seek(700000)
    f.write(b"end")
PY
for kind in single dup; do
    truncate -s 300M "$TMP/$kind.img"
    compress=()
    [ $kind = single ] || compress=(--compress zstd)
    mkfs.btrfs -q -m dup -d $kind "${compress[@]}" --rootdir "$TMP/files" "$TMP/$kind.img" >/dev/null
    mkdir "$TMP/$kind"
    "$TMP/test" "$TMP/$kind.img" copy "$TMP/$kind"
    diff -r "$TMP/files" "$TMP/$kind" >/dev/null || fail "the reader does not give the files of the $kind disk"
done

# A person can own C:\, and then owns the top folder of each snapshot too.
mkdir -p "$TMP/owned/Windows" "$TMP/owned/snapshot/Windows"
touch "$TMP/owned/Windows/file" "$TMP/owned/snapshot/Windows/file"
[ "$(id -u)" != 0 ] || chown -R 1000 "$TMP/owned"
truncate -s 300M "$TMP/owned.img"
mkfs.btrfs -q --rootdir "$TMP/owned" --subvol snapshot "$TMP/owned.img" >/dev/null

# The newest folder has the highest number, so nothing comes after it in the index.
mkdir "$TMP/last" "$TMP/last-copy"
truncate -s 300M "$TMP/last.img"
mkfs.btrfs -q --rootdir "$TMP/last" "$TMP/last.img" >/dev/null
"$TMP/test" "$TMP/last.img" copy "$TMP/last-copy" || fail "the reader can't list an empty folder at the end of the index"

# Each part has its own copy of the disk in memory, so they run at the same time.
parts=("owned owners" "single metadata" "dup metadata" "single both" "single supers" "single data MARKED error"
    "dup data MARKED right")
for seed in 1 2 3 4; do
    parts+=("dup fuzz $seed ${ROUNDS:-60}")
done
pids=()
for i in "${!parts[@]}"; do
    read -r kind args <<<"${parts[$i]}"
    # shellcheck disable=SC2086
    timeout 300 "$TMP/test" "$TMP/$kind.img" $args >"$TMP/$i.txt" 2>&1 &
    pids+=($!)
done
bad=0
for i in "${!parts[@]}"; do
    echo "${parts[$i]}"
    wait "${pids[$i]}" || { bad=1; echo "  this part failed"; }
    head -${LINES_SHOWN:-30} "$TMP/$i.txt" | sed 's/^/  /'
done
[ $bad = 0 ] || fail "the boot loader's reader"
echo PASS
