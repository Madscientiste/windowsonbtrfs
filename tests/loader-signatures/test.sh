#!/usr/bin/env bash
# Runs our boot loader's signature check on Linux, without a VM: on the real boot files, then on damaged copies.
# Usage: tests/loader-signatures/test.sh DISK.qcow2
#   DISK: the disk of a lab VM with Windows on btrfs. The VM must be off.
# DRIVER_CERT=FILE is the certificate of our btrfs driver (default: the lab's test certificate).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
DISK="${1:?usage: test.sh DISK.qcow2}"
DRIVER_CERT="${DRIVER_CERT:-$LAB/cache/test-signing/cert.pem}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

"$HERE/build.sh" "$TMP"

mkdir "$TMP/all" "$TMP/microsoft" "$TMP/ours"
openssl x509 -in "$ROOT/system/bootloader/src/signatures/keys/microsoft-root-2010.pem" -outform DER -out "$TMP/microsoft/root.der"
openssl x509 -in "$DRIVER_CERT" -outform DER -out "$TMP/ours/driver.der"
cp "$TMP/microsoft/root.der" "$TMP/ours/driver.der" "$TMP/all/"

"$ROOT/tools/lab/check-disk.sh" "$DISK" btrfs restore -i --path-regex \
    '^/(|Windows(|/System32(|/CatRoot(|/.*)|/drivers(|/[^/]*\.sys)|/config(|/SYSTEM)|/[^/]*\.(dll|exe|sys|DLL|EXE))))$' \
    {} "$TMP" >/dev/null
cd "$TMP/Windows/System32"
catalogs="$(echo CatRoot/\{F750E6C3-*)"

fail() { echo "FAIL: $*" >&2; exit 1; }

echo "The boot files: the kernel, the boot drivers and all they import."
mapfile -t boot < <(python3 -I "$HERE/boot-files.py" .)
[ "${#boot[@]}" -ge 50 ] || fail "only ${#boot[@]} boot files found"
# The stock WinBtrfs is signed with a key of its author. The loader must refuse it, and lab VMs don't boot from it.
ours=()
for f in "${boot[@]}"; do
    case "$f" in
        drivers/btrfs.sys) ;;
        *) ours+=("$f") ;;
    esac
done
"$TMP/test" check "$TMP/all" "$catalogs" "${ours[@]}" | tee "$TMP/boot.txt"
grep -q ' 0 refused' "$TMP/boot.txt" || fail "a boot file was refused"

echo "Every driver, so that the catalogs are used too."
"$TMP/test" check "$TMP/all" "$catalogs" drivers/*.sys >"$TMP/drivers.txt" || true
grep -v '^catalog' "$TMP/drivers.txt"
if grep '^refused' "$TMP/drivers.txt" | grep -v '^refused: drivers/btrfs.sys: it is signed by a key'; then
    fail "a driver was refused"
fi
# That file is the original one, so the advice must not be to put the original back.
! grep -A1 '^refused: drivers/btrfs.sys' "$TMP/drivers.txt" | grep -q 'original file back' ||
    fail "wrong advice for a file that is original but not trusted"
# The first driver that only a catalog vouches for, and that catalog.
read -r catalog_driver catalog < <(sed -n 's/^catalog: \([^:]*\): \(.*\)/\1 \2/p' "$TMP/drivers.txt") || true
[ -n "$catalog_driver" ] || fail "no driver was checked through a catalog"

echo "Each key only vouches for its own files."
! "$TMP/test" check "$TMP/ours" "$catalogs" ntoskrnl.exe >/dev/null || fail "the kernel passed without Microsoft's root"
lab_driver=
for f in drivers/btrfs.sys drivers/btrfs-*.sys; do
    # The installer gives our driver the name of the stock one, and the stock one was refused above.
    [ ! -f "$f" ] || grep -q "^refused: $f:" "$TMP/drivers.txt" || lab_driver="$f"
done
[ -n "$lab_driver" ] || fail "no driver of ours on this disk"
"$TMP/test" check "$TMP/all" "$catalogs" "$lab_driver" >/dev/null || fail "our driver $lab_driver was refused"
! "$TMP/test" check "$TMP/microsoft" "$catalogs" "$lab_driver" >/dev/null || fail "our driver passed without our key"
echo "Our driver: $lab_driver"
"$TMP/test" damage "$TMP/all" "$catalogs" "$lab_driver" 200 || fail "a changed $lab_driver was accepted"

echo "One changed byte: 300 times for two drivers, 20 for the kernel, 15 for a driver that a catalog vouches for."
for f in hal.dll drivers/disk.sys; do
    "$TMP/test" damage "$TMP/all" "$catalogs" "$f" 300 || fail "a changed $f was accepted"
done
"$TMP/test" damage "$TMP/all" "$catalogs" ntoskrnl.exe 20 || fail "a changed kernel was accepted"
"$TMP/test" damage "$TMP/all" "$catalogs" "$catalog_driver" 15 || fail "a changed $catalog_driver was accepted"

echo "A signature inside that nobody can read does not hide a good catalog."
"$TMP/test" unreadable "$TMP/all" "$catalogs" "$catalog_driver" || fail "the catalog did not count"

echo "Damaged signatures."
"$TMP/test" fuzz "$TMP/all" "$catalogs" drivers/disk.sys 3000
"$TMP/test" fuzz "$TMP/all" "$catalogs" "$catalogs/$catalog" 3000 || fail "a damaged catalog was accepted"
echo PASS
