#!/usr/bin/env bash
# Runs tools/driver-update/back-from-linux.sh on a made-up C:, once as it should be, and with each thing that it must refuse.
# Usage: tests/driver-update-linux/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cases=0

# c_drive [OLD [NEW]]: a new C: with an update from OLD to NEW, by these names in the note.
c_drive() {
    rm -rf "$TMP/c" "$TMP/elsewhere"
    mkdir -p "$TMP/c/Windows/System32/drivers" "$TMP/elsewhere"
    cd "$TMP/c/Windows/System32/drivers"
    echo old >old.sys
    echo new | tee new.sys >"$TMP/elsewhere/file"
    note "${1:-old.sys}" "${2:-new.sys}"
}
note() { printf '%s  %s\n' "$(echo old | sha256sum | cut -c 1-64)" "$1" "$(echo new | sha256sum | cut -c 1-64)" "$2" >btrfs-update.sha256; }
# expect WHAT ANSWER NEW: the script gives this answer, new.sys then holds NEW, and the file elsewhere is as before.
expect() {
    said="$(sh "$HERE/../../tools/driver-update/back-from-linux.sh" "$TMP/c" 2>&1 || true)"
    [[ "$said" == "$2"* ]] || { echo "FAIL: $1: it said: $said" && exit 1; }
    [ "$(cat "$TMP/c/Windows/System32/drivers/new.sys")" = "$3" ] || { echo "FAIL: $1: new.sys is wrong" && exit 1; }
    [ "$(cat "$TMP/elsewhere/file")" = new ] || { echo "FAIL: $1: it changed another file" && exit 1; }
    cases=$((cases + 1))
}

c_drive && expect "a normal way back" "DONE: Windows uses old.sys" old
c_drive && echo bad >old.sys && expect "a damaged old driver" "STOPPED: the old driver old.sys is gone or damaged" new
c_drive old.sys ../../../../elsewhere/file && expect "a new name with a folder" "STOPPED: the note names a file in another folder" new
c_drive ../drivers/old.sys && expect "an old name with a folder" "STOPPED: the note names a file in another folder" new
c_drive && ln -sf "$TMP/elsewhere/file" new.sys && expect "a link as the new driver" "STOPPED: new.sys is a link" new
c_drive && mv old.sys real.sys && ln -s real.sys old.sys && expect "a link as the old driver" "STOPPED: old.sys is a link" new
c_drive && mv btrfs-update.sha256 real && ln -s real btrfs-update.sha256 && expect "a link as the note" "STOPPED: btrfs-update.sha256 is a link" new
c_drive && cd "$TMP" && mv c/Windows/System32/drivers drivers && ln -s "$TMP/drivers" c/Windows/System32/drivers
expect "a link as the folder" "STOPPED: the folder of the drivers is a link" new
echo "PASS: $cases cases"
