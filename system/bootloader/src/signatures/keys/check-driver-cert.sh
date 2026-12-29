#!/usr/bin/env bash
# Says whether the loader will trust this certificate for our btrfs driver. The loader only accepts a self-signed
# certificate with an RSA key of 2048 bits or more, a SHA-2 signature and the code signing use. Any other
# certificate would build fine, and then the loader would refuse our driver at every start.
# Usage: system/bootloader/src/signatures/keys/check-driver-cert.sh CERT.pem
set -euo pipefail
cert="${1:?usage: check-driver-cert.sh CERT.pem}"
fail() { echo "$cert can't be the certificate of our driver: $*" >&2; exit 1; }

text="$(openssl x509 -in "$cert" -noout -text 2>/dev/null)" || fail "it is not a certificate"
# The loader has no other certificates of this maker to follow, so this one has to vouch for itself.
openssl verify -CAfile "$cert" "$cert" >/dev/null 2>&1 || fail "another certificate signed it, so it is not self-signed"
grep -q 'Public Key Algorithm: rsaEncryption' <<<"$text" || fail "its key is not RSA"
bits="$(sed -n 's/.*Public-Key: (\([0-9]*\) bit).*/\1/p' <<<"$text")"
[ "${bits:-0}" -ge 2048 ] || fail "its key has ${bits:-0} bits, and the loader asks for 2048 or more"
grep -Eq 'Signature Algorithm: sha(256|384|512)WithRSAEncryption' <<<"$text" ||
    fail "it is not signed with SHA-256, SHA-384 or SHA-512"
grep -A1 'X509v3 Extended Key Usage' <<<"$text" | grep -q 'Code Signing' || fail "it lacks the code signing use"
