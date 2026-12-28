#!/usr/bin/env bash
# Install a real monthly Windows update in a VM, restart, and check the build number and the files.
# Usage: tests/windows-update/test.sh VM
#        UPDATE=ID picks another update: its ID in Microsoft's Update Catalog, for the same Windows version.
# The VM has no network: this script downloads the update (5 GB) and gives it to the VM on a DVD.
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
# KB5143899, December 2026, for Windows 11 26H2: build 26300.10253.
UPDATE="${UPDATE:-81212b30-5f54-4b3f-8131-49f1625db979}"
ISO="$LAB/iso/updates/$UPDATE.iso"
export RUN_DIR="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-windows-update}"

if [ ! -f "$ISO" ]; then
    files="$LAB/iso/updates/$UPDATE"
    mkdir -p "$files"
    curl -sSfL --data-urlencode "updateIDs=[{\"size\":0,\"languages\":\"\",\"uidInfo\":\"$UPDATE\",\"updateID\":\"$UPDATE\"}]" \
        https://www.catalog.update.microsoft.com/DownloadDialog.aspx |
        grep -oP "\.(url|sha256) = '\K[^']+" >"$files/list.txt" || die "the catalog does not know $UPDATE"
    while read -r url && read -r sum; do
        file="$(basename "$url")"
        file="${file%_*}.msu"
        curl -sSfL --retry 3 -o "$files/$file" "$url"
        [ "$(openssl dgst -sha256 -binary "$files/$file" | base64)" = "$sum" ] || die "$file does not match Microsoft's checksum"
    done <"$files/list.txt"
    genisoimage -quiet -udf -allow-limited-size -iso-level 3 -V UPDATE -o "$ISO.part" "$files"/*.msu
    mv "$ISO.part" "$ISO"
    echo "The DVD holds the update now, so $files can go."
fi

RUN_TIMEOUT="${RUN_TIMEOUT:-2h}" "$ROOT/tools/lab/vm.sh" run "$VM" "$ROOT/tests/windows-update/job" "$ISO"
cat "$RUN_DIR/out/results.txt"
before="$(sed -n 's/.*build before: \([0-9.]*\).*/\1/p' "$RUN_DIR/out/results.txt")"
after="$(sed -n 's/.*build after: \([0-9.]*\).*/\1/p' "$RUN_DIR/out/results.txt")"
[ -n "$after" ] || die "FAIL: the update was refused"
[ "$after" != "$before" ] || die "FAIL: Windows took the update back"
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN_DIR/disk.qcow2" >"$RUN_DIR/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN_DIR/check.txt"
fi
echo "PASS: from $before to $after"
