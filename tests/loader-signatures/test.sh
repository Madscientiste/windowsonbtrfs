#!/usr/bin/env bash
# Runs our boot loader's signature check on Linux, without a VM: on the real boot files, then on damaged copies.
# Usage: tests/loader-signatures/test.sh DISK.qcow2
#   DISK: the disk of a lab VM with Windows on btrfs. The VM must be off.
# DRIVER_CERT=FILE is the certificate of our btrfs driver (default: the lab's test certificate).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../lab/env.sh"
use_btrfs_progs
use_mbedtls
DISK="${1:?usage: test.sh DISK.qcow2}"
DRIVER_CERT="${DRIVER_CERT:-$LAB/cache/test-signing/cert.pem}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

flags=(-g -O2 -fsanitize=address,undefined "-I$MBEDTLS/include" "-DMBEDTLS_CONFIG_FILE=\"$ROOT/bootloader/mbedtls-config.h\"")
for f in asn1parse asn1write bignum bignum_core constant_time md oid pk pk_wrap pkparse platform_util rsa \
    rsa_alt_helpers sha256 sha512 x509 x509_crt; do
    gcc "${flags[@]}" -c "$MBEDTLS/library/$f.c" -o "$TMP/$f.o" &
done
wait
g++ -std=c++20 -Wall -Wextra "${flags[@]}" "$HERE/main.cpp" "$ROOT/bootloader/sigcheck.cpp" "$TMP"/*.o -o "$TMP/test"

mkdir "$TMP/all" "$TMP/microsoft" "$TMP/ours"
openssl x509 -in "$ROOT/bootloader/keys/microsoft-root-2010.pem" -outform DER -out "$TMP/microsoft/root.der"
openssl x509 -in "$DRIVER_CERT" -outform DER -out "$TMP/ours/driver.der"
cp "$TMP/microsoft/root.der" "$TMP/ours/driver.der" "$TMP/all/"

"$ROOT/lab/check-disk.sh" "$DISK" btrfs restore -i --path-regex \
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
# The first driver that only a catalog vouches for, and that catalog.
read -r catalog_driver catalog < <(sed -n 's/^catalog: \([^:]*\): \(.*\)/\1 \2/p' "$TMP/drivers.txt") || true
[ -n "$catalog_driver" ] || fail "no driver was checked through a catalog"

echo "Each key only vouches for its own files."
! "$TMP/test" check "$TMP/ours" "$catalogs" ntoskrnl.exe >/dev/null || fail "the kernel passed without Microsoft's root"
lab_driver="$(find drivers -name 'btrfs-lab-*.sys' | sort | tail -n 1)"
if [ -n "$lab_driver" ]; then
    "$TMP/test" check "$TMP/all" "$catalogs" "$lab_driver" >/dev/null || fail "our driver $lab_driver was refused"
    ! "$TMP/test" check "$TMP/microsoft" "$catalogs" "$lab_driver" >/dev/null || fail "our driver passed without our key"
    "$TMP/test" damage "$TMP/all" "$catalogs" "$lab_driver" 200 || fail "a changed $lab_driver was accepted"
else
    echo "(no driver of ours on this disk, so that part is skipped)"
fi

echo "A signer we trust still needs the code signing use."
for use in code-use server-use no-use; do
    mkdir "$TMP/$use"
    openssl x509 -in "$HERE/fixtures/$use.pem" -outform DER -out "$TMP/$use/signer.der"
done
"$TMP/test" check "$TMP/code-use" "$catalogs" "$HERE/fixtures/code-use.exe" >/dev/null || fail "a code signer was refused"
for use in server-use no-use; do
    ! "$TMP/test" check "$TMP/$use" "$catalogs" "$HERE/fixtures/$use.exe" >/dev/null || fail "the signer $use passed"
done

echo "One changed byte: 300 times for two drivers, 20 for the kernel, 15 for a driver that a catalog vouches for."
for f in hal.dll drivers/disk.sys; do
    "$TMP/test" damage "$TMP/all" "$catalogs" "$f" 300 || fail "a changed $f was accepted"
done
"$TMP/test" damage "$TMP/all" "$catalogs" ntoskrnl.exe 20 || fail "a changed kernel was accepted"
"$TMP/test" damage "$TMP/all" "$catalogs" "$catalog_driver" 15 || fail "a changed $catalog_driver was accepted"

echo "Damaged signatures."
"$TMP/test" fuzz "$TMP/all" "$catalogs" drivers/disk.sys 3000
"$TMP/test" fuzz "$TMP/all" "$catalogs" "$catalogs/$catalog" 3000 || fail "a damaged catalog was accepted"
echo PASS
