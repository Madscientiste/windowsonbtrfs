#!/usr/bin/env bash
# Build the boot loader (quibble.efi) and its btrfs reader (btrfs.efi) on Linux.
# Usage: system/bootloader/build.sh
# Output: .lab/bootloader/, with an empty boot.log for the boot partition
# BUILD=NAME keeps a build apart, in .lab/bootloader-NAME/, so two people can build at once.
# DEFINE=NAME=VALUE builds with that macro set, such as TEST_FAULT=20 (tests/README.md).
# DRIVER_CERT=FILE is the certificate that signs our btrfs driver (default: the lab's test certificate).
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
HERE="$ROOT/system/bootloader"
CACHE="$LAB/cache"
OUT="$LAB/bootloader${BUILD:+-$BUILD}"
WORK="$CACHE/bootloader-build${BUILD:+-$BUILD}"

# The loader trusts Microsoft's root for Windows, and DRIVER_CERT for our btrfs driver.
DRIVER_CERT="${DRIVER_CERT:-$CACHE/test-signing/cert.pem}"
[ -f "$DRIVER_CERT" ] || die "no certificate for our driver at $DRIVER_CERT: run system/driver/build.sh, or set DRIVER_CERT"
"$HERE/src/signatures/keys/check-driver-cert.sh" "$DRIVER_CERT"

use_mbedtls
source_at gnu-efi-4.0.4 https://github.com/ncroxon/gnu-efi 4.0.4 37cd8f069bde6715eebdc5e38a8f15ee6de5edcf
source_at freetype-2.13.0 https://github.com/freetype/freetype VER-2-13-0 de8b92dd7ec634e9e2b25ef534c54a3537555c11
source_at harfbuzz-6.0.0 https://github.com/harfbuzz/harfbuzz 6.0.0 afcae83a064843d71d47624bc162e121cc56c08b
# Selawik is Microsoft's free font with the measures of Segoe UI, the font of Windows.
fetch https://github.com/microsoft/Selawik/releases/download/1.01/Selawik_Release.zip \
    3f62c51e05e3b5a1e6241cf92a371f0be2ea1183aa87b30718bbd40832a8d423 "$CACHE/selawik-1.01.zip"
python3 -I -m zipfile -e "$CACHE/selawik-1.01.zip" "$CACHE/selawik"

# The boot log shows this. A "+" marks a build of files that no commit has.
version="$(git -C "$ROOT" log -1 --format='%h %cs' 2>/dev/null)" || version=unknown
git -C "$ROOT" diff --quiet HEAD -- system/bootloader 2>/dev/null || version="${version/ /+ }"

mkdir -p "$WORK" "$OUT"
"$HERE/src/signatures/keys/embed.py" "$HERE"/src/signatures/keys/*.pem "$DRIVER_CERT" >"$WORK/sigkeys.cpp"
x86_64-w64-mingw32-gcc -O2 -ffreestanding -fno-builtin -Wall -c "$HERE/src/compat.c" -o "$WORK/compat.o"
{
    cmake -S "$HERE" -B "$WORK" -G Ninja \
        -DCMAKE_TOOLCHAIN_FILE="$HERE/mingw-amd64.cmake" -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_POLICY_VERSION_MINIMUM=3.5 -DMBEDTLS_DIR="$MBEDTLS" -DGNU_EFI_DIR="$CACHE/gnu-efi-4.0.4" \
        -DFREETYPE_DIR="$CACHE/freetype-2.13.0" -DHARFBUZZ_DIR="$CACHE/harfbuzz-6.0.0" -DFONT_DIR="$CACHE/selawik" \
        -DCMAKE_EXE_LINKER_FLAGS_RELEASE=-nostdlib \
        "-DLOADER_VERSION=$version" \
        "-DCMAKE_CXX_FLAGS=${DEFINE:+-D$DEFINE}" \
        -DCMAKE_CXX_STANDARD_LIBRARIES="$WORK/compat.o -lgcc" &&
        ninja -j6 -C "$WORK" quibble btrfs
} >"$WORK/build.log" 2>&1 || { tail -20 "$WORK/build.log" >&2; exit 1; }

for f in "$WORK"/{quibble,btrfs}.efi; do
    if x86_64-w64-mingw32-objdump -p "$f" | grep -q 'DLL Name'; then
        echo "$f imports a DLL, so the firmware cannot load it" >&2
        exit 1
    fi
    cp "$f" "$OUT/"
done
# An empty boot log (docs/boot-log.md): 64 blocks of spaces. With this file there, the loader never has to make one.
for _ in {1..64}; do printf '%2047s\n' ""; done >"$OUT/boot.log"
echo "Built the boot loader in $OUT"
