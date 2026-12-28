#!/usr/bin/env bash
# Checks that all our patches still apply, in the order the builds use. It needs no compiler and changes no files:
# the patches go into a copy of Git's index.
# Usage: tests/patches/test.sh   (after the first build of the driver and the boot loader)
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-patches}"
mkdir -p "$RUN"
failed=0
shopt -s nullglob # system/driver/experimental/ can be empty

# try NAME SOURCE [OPTION]... -- PATCH...
try() {
    local name="$1" src="$2" options=() patch
    shift 2
    while [ "$1" != -- ]; do options+=("$1"); shift; done
    shift
    [ -d "$src" ] || die "no sources in $src: build that part once first"
    export GIT_INDEX_FILE="$RUN/$name.index"
    git -C "$src" read-tree HEAD
    # Quibble keeps its btrfs reader in a repository of its own, and some patches change that one too.
    if [ -e "$src/btrfs/.git" ]; then
        GIT_ALTERNATE_OBJECT_DIRECTORIES="$(env -u GIT_INDEX_FILE git -C "$src/btrfs" rev-parse --path-format=absolute --git-path objects)"
        export GIT_ALTERNATE_OBJECT_DIRECTORIES
        git -C "$src" rm -q --cached btrfs
        git -C "$src" read-tree --prefix=btrfs/ "$(env -u GIT_INDEX_FILE git -C "$src/btrfs" rev-parse 'HEAD^{tree}')"
    fi
    for patch in "$@"; do
        git -C "$src" apply --cached "${options[@]}" "$patch" 2>"$RUN/error.txt" ||
            { echo "FAIL: $name: ${patch#"$ROOT/"}"; cat "$RUN/error.txt"; failed=1; break; }
    done
    unset GIT_INDEX_FILE GIT_ALTERNATE_OBJECT_DIRECTORIES
    [ "$failed" = 1 ] || echo "$name: $# patches apply"
}

try driver "$LAB/cache/winbtrfs-src" -- "$ROOT"/system/driver/patches/*.patch "$ROOT"/system/driver/experimental/*.patch
try bootloader "$LAB/cache/quibble-src-pr144" -C1 -- "$ROOT"/system/bootloader/patches/*.patch
[ "$failed" = 0 ] || exit 1
echo "PASS: all patches apply"
