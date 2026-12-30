#!/usr/bin/env bash
# Make a base VM with Secure Boot on and our own keys, on top of one from tools/lab/update-driver.sh.
# Usage: tools/lab/secure-boot.sh VM
# BUILD=NAME takes the loader that was built with the same BUILD. Running it again then replaces the VM.
# Output: base VM named VM-secureboot, without test mode. It only stores its difference with VM, so keep both.
# The firmware then only starts what our key or Microsoft's signed, like a laptop set up with sbctl.
set -euo pipefail
. "$(dirname "$0")/env.sh"
VM="${1:?usage: secure-boot.sh VM}"
BASE="$LAB/vms/$VM"
DST="$BASE-secureboot"
KEYS="$LAB/cache/secure-boot"
[ -f "$BASE/freeldr.ini" ] || die "$VM was not made by tools/lab/update-driver.sh"
find_ovmf
[ -f "$OVMF_CODE_SECURE" ] || die "no firmware with Secure Boot at $OVMF_CODE_SECURE"
make_room "$VM-secureboot"

mkdir "$DST"
trap '[ -f "$DST/os.txt" ] || rm -rf "$DST"' EXIT
[ -z "${BUILD:-}" ] || echo "$BUILD" >"$DST/build"
qemu-img create -q -f qcow2 -b "$BASE/disk.qcow2" -F qcow2 "$DST/disk.qcow2"
cp -r "$BASE/tpm" "$DST/"
grep -v TESTSIGNING "$BASE/freeldr.ini" >"$DST/freeldr.ini"
echo "keys in $KEYS" >"$DST/secure-boot"
"$ROOT/tools/lab/update-bootloader.sh" "$(basename "$DST")"
owner="$(uuidgen)"
uvx --quiet --from virt-firmware==26.12.1 virt-fw-vars -i "$BASE/vars.fd" -o "$DST/vars.fd" \
    --enroll-cert "$KEYS/PK.crt" --add-kek "$owner" "$KEYS/KEK.crt" --add-db "$owner" "$KEYS/db.crt" --sb 2>/dev/null
cp "$BASE/os.txt" "$DST/"
chmod a-w "$DST/disk.qcow2" "$DST/vars.fd"
echo "Base VM ready: $DST"
