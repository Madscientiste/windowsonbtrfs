#!/usr/bin/env bash
# Make the policy that tells Microsoft's boot loader to trust the btrfs driver while Secure Boot is on.
# Usage: system/driver/policy/make.sh TEMPLATE DRIVER_CERT KEY.key KEY.crt OUT_DIR
#   TEMPLATE: the file that template.ps1 made in Windows
#   DRIVER_CERT: the certificate that signs btrfs.sys
#   KEY: the PC's own Secure Boot platform key, and its certificate
# Output: OUT_DIR/{6D0A7F15-2B43-4C9E-8F61-0E57B294D83C}.cip, for EFI/Microsoft/Boot/CiPolicies/Active on the
# boot partition. The boot loader looks for that name, so keep it.
#
# Windows' own tool writes the format of TEMPLATE, and it only runs on Windows. Two hashes in it stand for the
# certificates, and this script fills them in.
set -euo pipefail
usage="usage: make.sh TEMPLATE DRIVER_CERT KEY.key KEY.crt OUT_DIR"
TEMPLATE="${1:?$usage}" DRIVER_CERT="${2:?$usage}" KEY="${3:?$usage}" CERT="${4:?$usage}" OUT_DIR="${5:?$usage}"
[ -f "$TEMPLATE" ] || {
    echo "no $TEMPLATE: make it in Windows with template.ps1, or with tools/lab/policy-template.sh" >&2; exit 1
}
OUT="$OUT_DIR/{6D0A7F15-2B43-4C9E-8F61-0E57B294D83C}.cip"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# Windows knows a signer by the hash of the signed part of its certificate.
signed_part() {
    openssl x509 -in "$1" -noout -text | grep -q 'Signature Algorithm: sha256' || {
        echo "$1 is not signed with SHA-256" >&2; exit 1
    }
    openssl x509 -in "$1" -outform DER | openssl asn1parse -inform DER -strparse 4 -noout -out "$TMP/part"
    sha256sum "$TMP/part" | cut -c1-64
}
driver="$(signed_part "$DRIVER_CERT")"
signer="$(signed_part "$CERT")"
python3 -I - "$TEMPLATE" "$TMP/policy.bin" "$signer" "$driver" <<'PY'
import sys
source, target, signer, driver = sys.argv[1:]
policy = open(source, "rb").read()
for mark, value in ((b"\x11" * 32, signer), (b"\x22" * 32, driver)):
    assert policy.count(mark) == 1 and len(bytes.fromhex(value)) == 32
    policy = policy.replace(mark, bytes.fromhex(value))
open(target, "wb").write(policy)
PY

openssl cms -sign -binary -nodetach -nosmimecap -md sha256 -econtent_type 1.3.6.1.4.1.311.79.1 \
    -signer "$CERT" -inkey "$KEY" -in "$TMP/policy.bin" -outform DER -out "$TMP/signed"
# openssl writes format version 3 (CMS). Windows then unwraps the content once too often and sees an empty policy.
# It wants version 1 (PKCS #7). The signature does not cover this number.
[ "$(xxd -s 23 -l 3 -p "$TMP/signed")" = 020103 ] || {
    echo "openssl wrote another format than expected" >&2; exit 1
}
printf '\x01' | dd of="$TMP/signed" bs=1 seek=25 conv=notrunc status=none
openssl cms -verify -binary -inform DER -in "$TMP/signed" -CAfile "$CERT" -purpose any -out /dev/null 2>/dev/null ||
    {
        echo "the signature is not valid" >&2; exit 1
    }
mkdir -p "$OUT_DIR"
cp "$TMP/signed" "$OUT"
echo "Made $OUT"
