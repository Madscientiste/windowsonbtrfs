#!/usr/bin/env bash
# Collect the licence texts of everything on the USB stick that is not Microsoft's.
# Usage: apps/installer/licences.sh OUT_DIR             (needs system/bootloader/build.sh first, and the image lab-installer)
#        apps/installer/licences.sh OUT_DIR programs    only those of WoB Manager and the programs beside it
# It stops when a text is missing. LICENSES/README.md says which part has which licence.
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
OUT="${1:?usage: licences.sh OUT_DIR [programs]}"
CARGO="$LAB/cache/installer/cargo"
mkdir -p "$OUT/rust"

cp "$ROOT/LICENSE" "$OUT/LGPL-3.0.txt"
cp "$ROOT/LICENSES/README.md" "$ROOT/LICENSES/GPL-3.0.txt" "$OUT/"
use_blood "$LAB/cache"
for text in LICENSE THIRD-PARTY-NOTICES.md UNICODE-LICENSE.txt; do cp "$BLOOD_DIR/$text" "$OUT/blood-$text"; done

packages=(-p wob-logs-app -p wob-resize -p wob-snapshot -p wob-setup -p wob-update)
if [ "${2:-}" != programs ]; then
    packages+=(-p wob-install)
    # The comment at the top of a file, for code that has its licence only there.
    top_comment() {
        local text
        text="$(sed -n '/\/\*/,/\*\//p; /\*\//q' "$1")"
        grep -qiE 'licen[cs]e|permission|redistribution' <<<"$text" || die "no licence at the top of $1"
        echo "$text"
    }
    # The folder of a downloaded source. An older version can still lie in the cache, so the build must use this one.
    source_dir() {
        grep -qE "source_at $1 " "$ROOT/system/bootloader/build.sh" "$ROOT/tools/lab/env.sh" ||
            die "the boot loader no longer uses $1: change the version in licences.sh"
        echo "$LAB/cache/$1"
    }
    freetype="$(source_dir freetype-2.13.0)"
    harfbuzz="$(source_dir harfbuzz-6.0.0)"
    mbedtls="$(source_dir mbedtls-3.6.8)"
    gnu_efi="$(source_dir gnu-efi-4.0.4)"

    cp "$ROOT/LICENSES/OFL-selawik.txt" "$OUT/"
    cp "$ROOT/system/driver/libs/zlib/LICENSE" "$OUT/zlib.txt"
    cp "$ROOT/system/driver/libs/zstd/LICENSE" "$OUT/zstd.txt"
    top_comment "$ROOT/system/driver/src/disk/checksums/blake2b-ref.c" >"$OUT/blake2.txt"
    top_comment "$ROOT/system/bootloader/libs/xxhash.c" >"$OUT/xxhash.txt"
    top_comment "$ROOT/system/bootloader/libs/tinymt32.h" >"$OUT/tinymt.txt"
    # FreeType's readers for two old font formats have a licence of their own, in their README.
    cat "$freetype/docs/FTL.TXT" "$freetype"/src/{bdf,pcf}/README >"$OUT/freetype.txt"
    cp "$harfbuzz/COPYING" "$OUT/harfbuzz.txt"
    cp "$mbedtls/LICENSE" "$OUT/mbedtls.txt"
    # The boot loader only uses its header files. These two texts cover them.
    cat "$gnu_efi"/licenses/LICENSE.{efilib,edk2} >"$OUT/gnu-efi.txt"
fi

in_docker() { docker run --rm --network none --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo \
    -v "$CARGO:/cargo" -v "$ROOT:/repo:ro" -w /repo lab-installer "$@"; }
# GCC and mingw-w64 put small parts of themselves in each program.
in_docker cat /usr/share/doc/gcc-mingw-w64-base/copyright >"$OUT/gcc.txt"
in_docker cat /usr/share/doc/mingw-w64-x86-64-dev/copyright >"$OUT/mingw-w64.txt"
# shellcheck disable=SC2016  # for the shell in the container
in_docker sh -c 'cat "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html"' >"$OUT/rust/standard-library.html"

crates="$(in_docker cargo tree --locked --offline "${packages[@]}" --target x86_64-pc-windows-gnu -e normal \
    --prefix none --format '{p}' | grep -v '(/repo/' | awk 'NF {print $1 "-" substr($2, 2)}' | sort -u)"
[ -n "$crates" ] || die "cargo listed no library"
for crate in $crates; do
    # It has no text of its own. Both come from one repository, whose texts are in evtx.
    from="${crate/#utf16-simd-0.3.0/evtx-0.18.0}"
    mapfile -t texts < <(find "$CARGO"/registry/src/*/"$from" -maxdepth 1 -type f \
        \( -iname 'licen[cs]e*' -o -iname 'copying*' -o -iname 'unlicense*' \) | sort)
    [ "${#texts[@]}" -gt 0 ] || die "$crate has no licence text"
    cat "${texts[@]}" >"$OUT/rust/$crate.txt"
done

cat >"$OUT/SOURCE.txt" <<END
Built from commit $(git -C "$ROOT" describe --always --dirty --abbrev=40) of Windows on btrfs:
https://github.com/Madscientiste/windowsonbtrfs
If you have them: mkbtrfs.exe, ubtrfs.dll and shellbtrfs.dll are ready-made files of WinBtrfs 1.10:
https://github.com/maharmstone/btrfs/releases/tag/v1.10
END
empty="$(find "$OUT" -type f -empty)"
[ -z "$empty" ] || die "empty licence text: $empty"
