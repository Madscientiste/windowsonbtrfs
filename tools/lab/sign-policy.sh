#!/usr/bin/env bash
# Sign a Windows driver policy with a Secure Boot key (the platform key or the KEK).
# Usage: tools/lab/sign-policy.sh POLICY.bin KEY.key KEY.crt OUT.cip
# OUT goes on the boot partition as EFI/Microsoft/Boot/CiPolicies/Active/{POLICY-ID}.cip.
set -euo pipefail
. "$(dirname "$0")/env.sh"
POLICY="${1:?usage: sign-policy.sh POLICY.bin KEY.key KEY.crt OUT.cip}" KEY="${2:?}" CERT="${3:?}" OUT="${4:?}"
openssl cms -sign -binary -nodetach -nosmimecap -md sha256 -econtent_type 1.3.6.1.4.1.311.79.1 \
    -signer "$CERT" -inkey "$KEY" -in "$POLICY" -outform DER -out "$OUT"
# openssl writes version 3 (CMS). Windows then unwraps the content once too often and sees an empty policy.
# It wants version 1 (PKCS #7). The signature does not cover this number.
[ "$(xxd -s 23 -l 3 -p "$OUT")" = 020103 ] || die "openssl wrote another format than expected"
printf '\x01' | dd of="$OUT" bs=1 seek=25 conv=notrunc status=none
openssl cms -verify -binary -inform DER -in "$OUT" -CAfile "$CERT" -purpose any -out /dev/null 2>/dev/null ||
    die "the signature of $OUT is not valid"
