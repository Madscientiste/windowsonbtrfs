#!/usr/bin/env bash
# Checks what the boot loader does with the choice of a snapshot for one start, on Linux, with a stand-in for the
# firmware. A choice that is damaged, unknown or can't be removed must lead to the normal menu.
# Usage: tests/loader-once/test.sh     (after the first build of the boot loader)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
SRC="$ROOT/system/bootloader/src"
EFI="$LAB/cache/gnu-efi-4.0.4/inc"
[ -d "$EFI" ] || die "the boot loader's sources are missing: run system/bootloader/build.sh once"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
echo '#define LOADER_VERSION "1234567 2026-12-31"' >"$TMP/config.h"
g++ -std=c++20 -g -O1 -fshort-wchar "-fsanitize=address,undefined" -fno-sanitize=alignment -isystem "$EFI" -isystem "$EFI/x86_64" \
    "-I$TMP" "-I$SRC" "-D__stdcall=" -Dstrnicmp=strncasecmp -Wall -Wextra -Wno-address-of-packed-member -Wno-unused "$HERE/main.cpp" "$SRC/start/once.cpp" -o "$TMP/test"
"$TMP/test"
