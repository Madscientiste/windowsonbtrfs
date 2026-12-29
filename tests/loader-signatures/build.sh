#!/usr/bin/env bash
# Builds the test program of the boot loader's signature check for Linux, with the sanitizers on.
# Usage: tests/loader-signatures/build.sh OUT_DIR     (the program is OUT_DIR/test)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_mbedtls
OUT="${1:?usage: build.sh OUT_DIR}"

flags=(-g -O2 -fsanitize=address,undefined "-I$MBEDTLS/include" "-DMBEDTLS_CONFIG_FILE=\"$ROOT/system/bootloader/src/signatures/mbedtls-config.h\"")
for f in asn1parse asn1write bignum bignum_core constant_time md oid pk pk_wrap pkparse platform_util rsa \
    rsa_alt_helpers sha256 sha512 x509 x509_crt; do
    gcc "${flags[@]}" -c "$MBEDTLS/library/$f.c" -o "$OUT/$f.o" &
done
wait
g++ -std=c++20 -Wall -Wextra "${flags[@]}" "$HERE/main.cpp" "$ROOT/system/bootloader/src/signatures/sigcheck.cpp" "$OUT"/*.o -o "$OUT/test"
