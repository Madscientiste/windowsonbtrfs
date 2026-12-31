#!/usr/bin/env bash
# Sign a Quibble build with the lab's own Secure Boot key, which it makes the first time.
# Usage: tools/lab/sign-efi.sh BUILD_DIR OUT_DIR
# Keys: .lab/cache/secure-boot/{PK,KEK,db}.{key,crt}, for test VMs only.
set -euo pipefail
. "$(dirname "$0")/env.sh"
BUILD="$(realpath "${1:?usage: sign-efi.sh BUILD_DIR OUT_DIR}")"
OUT="${2:?usage: sign-efi.sh BUILD_DIR OUT_DIR}"
KEYS="$LAB/cache/secure-boot"
mkdir -p "$KEYS" "$OUT"
OUT="$(realpath "$OUT")"
for name in PK KEK db; do
    [ -f "$KEYS/$name.crt" ] || openssl req -x509 -newkey rsa:2048 -sha256 -nodes -days 3650 \
        -subj "/CN=Windows on btrfs lab $name" -keyout "$KEYS/$name.key" -out "$KEYS/$name.crt" 2>/dev/null
done
[ ! -f "$BUILD/boot.log" ] || cp "$BUILD/boot.log" "$OUT/"
docker build -q -t lab-winbtrfs "$ROOT/system/driver" >/dev/null
docker run --rm --network none --user "$(id -u):$(id -g)" \
    -v "$BUILD:/in:ro" -v "$OUT:/out" -v "$KEYS:/key:ro" lab-winbtrfs bash -euc '
    for name in quibble btrfs; do
        rm -f /out/$name.efi
        osslsigncode sign -h sha256 -certs /key/db.crt -key /key/db.key -in /in/$name.efi -out /out/$name.efi >/dev/null
    done'
