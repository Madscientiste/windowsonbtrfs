#!/usr/bin/env bash
# Makes the small signed programs of this folder again. Three have their own new signer each:
# one allowed to sign code, one allowed to sign web servers only, one with no list of uses.
# sha1-first.exe is signed twice by the code signer: first with SHA-1, then with SHA-256 inside that signature.
# The private keys are thrown away. Needs Docker, for the signing tool osslsigncode.
# Usage: tests/loader-signatures/fixtures/make.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../../tools/lab/env.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo 'int start(void) { return 0; }' >"$TMP/tiny.c"
x86_64-w64-mingw32-gcc -nostdlib -s -Wl,-e,start -o "$TMP/tiny.exe" "$TMP/tiny.c"

signer() {
    openssl req -x509 -newkey rsa:2048 -sha256 -nodes -days 36500 -subj "/CN=Test signer: $1" \
        "${@:2}" -keyout "$TMP/$1.key" -out "$HERE/$1.pem" 2>/dev/null
}
signer code-use -addext extendedKeyUsage=codeSigning
signer server-use -addext extendedKeyUsage=serverAuth
signer no-use

docker build -q -t lab-winbtrfs "$ROOT/system/driver" >/dev/null
docker run --rm --network none --user "$(id -u):$(id -g)" -v "$TMP:/tmp/work" -v "$HERE:/out" lab-winbtrfs bash -euc '
    for name in code-use server-use no-use; do
        rm -f /out/$name.exe
        osslsigncode sign -h sha256 -certs /out/$name.pem -key /tmp/work/$name.key \
            -in /tmp/work/tiny.exe -out /out/$name.exe >/dev/null
    done
    sign="osslsigncode sign -certs /out/code-use.pem -key /tmp/work/code-use.key"
    rm -f /out/sha1-first.exe
    $sign -h sha1 -in /tmp/work/tiny.exe -out /tmp/work/sha1.exe >/dev/null
    $sign -nest -h sha256 -in /tmp/work/sha1.exe -out /out/sha1-first.exe >/dev/null'
