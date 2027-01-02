#!/usr/bin/env bash
# Builds all files of a release, except the signature. tools/release.sh runs it, and so does the test of a whole update.
# Usage: tools/release-files.sh X.Y.Z OUTDIR      OUTDIR/changes.txt has one plain sentence for each change
# OUTDIR/files gets the setup file for people, and what WoB Manager takes: the driver, the programs and update.json.
set -euo pipefail
cd "$(dirname "$0")/.."
. tools/lab/env.sh
version="${1:?usage: release-files.sh X.Y.Z OUTDIR}" OUT="$(realpath "${2:?usage: release-files.sh X.Y.Z OUTDIR}")"
# The abilities that the driver needs of the boot loader, one bit each. 0: any one will do.
driver_needs=0
# With Secure Boot on, a PC only takes a driver with the certificate that it knows. system/driver/build.sh would make a new one.
certificate=8d49fd6926f9d143d02a1d4e403afcd49666b12c8b14b424b6f38e8dd65b2f43

grep -q . "$OUT/changes.txt" || die "$OUT/changes.txt is empty. Write one line that says what is new"
mine="$(openssl x509 -in "$LAB/cache/test-signing/cert.pem" -outform DER | sha256sum | cut -d' ' -f1)"
[ "$mine" = "$certificate" ] || die "this computer has another certificate for the driver, so a PC with Secure Boot would refuse it"

export WOB_VERSION="$version"
rm -rf "$OUT/programs" "$OUT/licences" "$OUT/files"
mkdir "$OUT/files"
export BUILD="release-$version"
system/driver/build.sh
system/bootloader/build.sh
apps/manager/build-all.sh "$OUT/programs"
apps/setup/build.sh "$OUT/files/WoB-Manager-Setup.exe" "$OUT/programs"
cp "$LAB/winbtrfs-release-$version/btrfs.sys" "$OUT/programs/"*.exe "$OUT/files/"
# Without a signature: with Secure Boot on, each PC signs them with its own key.
cp "$LAB/bootloader-release-$version/btrfs.efi" "$OUT/files/"
cp "$LAB/bootloader-release-$version/quibble.efi" "$OUT/files/loader.efi"
apps/installer/licences.sh "$OUT/licences"
(cd "$OUT" && zip -q -r files/licences.zip licences)
# For people with Linux too. Windows never needs it, so it is not in update.json.
tar -czf "$OUT/files/shared-drive-linux.tar.gz" --owner=0 --group=0 -C tools shared-drive-setup.sh shared-drive-sleep.sh

for name in btrfs.efi btrfs.sys loader.efi wob-logs.exe wob-manager.exe wob-resize.exe wob-setup.exe wob-snapshot.exe wob-update.exe; do
    jq -n --arg name "$name" --argjson size "$(stat -c %s "$OUT/files/$name")" \
        --arg sha256 "$(sha256sum <"$OUT/files/$name" | cut -d' ' -f1)" '$ARGS.named'
done | jq -s --arg version "$version" --argjson driver_needs "$driver_needs" --rawfile changes "$OUT/changes.txt" \
    '{product: "Windows on btrfs", $version, changes: ($changes | split("\n") | map(select(. != ""))), $driver_needs, files: .}' \
    >"$OUT/files/update.json"
echo "Built $OUT/files. Only update.json.minisig is missing"
