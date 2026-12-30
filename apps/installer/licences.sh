#!/usr/bin/env bash
# Collect the licence texts of everything on the USB stick that is not Microsoft's.
# Usage: apps/installer/licences.sh OUT_DIR      (needs system/bootloader/build.sh first, and the image lab-installer)
# It stops when a text is missing. LICENSES/README.md says which part has which licence.
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
OUT="${1:?usage: licences.sh OUT_DIR}"
CARGO="$LAB/cache/installer/cargo"
mkdir -p "$OUT/rust"

# The comment at the top of a file, for code that has its licence only there.
top_comment() { sed -n '/\/\*/,/\*\//p; /\*\//q' "$1"; }

cp "$ROOT/LICENSE" "$OUT/LGPL-3.0.txt"
cp "$ROOT/LICENSES/README.md" "$OUT/README.md"
cp "$ROOT/LICENSES/GPL-3.0.txt" "$ROOT/LICENSES/OFL-selawik.txt" "$OUT/"
cp "$ROOT/system/driver/libs/zlib/LICENSE" "$OUT/zlib.txt"
cp "$ROOT/system/driver/libs/zstd/LICENSE" "$OUT/zstd.txt"
top_comment "$ROOT/system/driver/src/disk/checksums/blake2b-ref.c" >"$OUT/blake2.txt"
top_comment "$ROOT/system/bootloader/libs/xxhash.c" >"$OUT/xxhash.txt"
top_comment "$ROOT/system/bootloader/libs/tinymt32.h" >"$OUT/tinymt.txt"
cp "$LAB/cache/freetype-2.13.0/docs/FTL.TXT" "$OUT/freetype.txt"
cp "$LAB/cache/harfbuzz-6.0.0/COPYING" "$OUT/harfbuzz.txt"
cp "$LAB/cache/mbedtls-3.6.8/LICENSE" "$OUT/mbedtls.txt"
cp "$LAB/cache/gnu-efi-4.0.4/licenses/LICENSE.BSD-3-Clause" "$OUT/gnu-efi.txt"

in_docker() { docker run --rm --network none --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo \
    -v "$CARGO:/cargo" -v "$ROOT:/repo:ro" -w /repo lab-installer "$@"; }
# GCC and mingw-w64 put small parts of themselves in each program.
in_docker cat /usr/share/doc/gcc-mingw-w64-base/copyright >"$OUT/gcc.txt"
in_docker cat /usr/share/doc/mingw-w64-x86-64-dev/copyright >"$OUT/mingw-w64.txt"
# shellcheck disable=SC2016  # for the shell in the container
in_docker sh -c 'cat "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html"' >"$OUT/rust/standard-library.html"

crates="$(in_docker cargo tree --locked --offline -p wob-install --target x86_64-pc-windows-gnu -e normal \
    --prefix none --format '{p}' | grep -v '(/repo/' | awk '{print $1 "-" substr($2, 2)}' | sort -u)"
[ -n "$crates" ] || die "cargo listed no library"
for crate in $crates; do
    mapfile -t texts < <(find "$CARGO"/registry/src/*/"$crate" -maxdepth 1 -type f \
        \( -iname 'licen[cs]e*' -o -iname 'copying*' -o -iname 'unlicense*' \) | sort)
    [ "${#texts[@]}" -gt 0 ] || die "$crate has no licence text"
    cat "${texts[@]}" >"$OUT/rust/$crate.txt"
done

echo "Built from commit $(git -C "$ROOT" describe --always --dirty --abbrev=40) of Windows on btrfs. Its source code is in that project." >"$OUT/SOURCE.txt"
empty="$(find "$OUT" -type f -empty)"
[ -z "$empty" ] || die "empty licence text: $empty"
