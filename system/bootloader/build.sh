#!/usr/bin/env bash
# Build Quibble (quibble.efi) and its btrfs reader (btrfs.efi) on Linux.
# Usage: system/bootloader/build.sh master|pr144
#   master: upstream, boots up to Windows 10 22H2
#   pr144:  upstream pull request 144, adds Windows 11 24H2
# Output: .lab/quibble/<version>/
# BUILD=NAME keeps a build apart, in .lab/quibble/<version>-NAME/, so two people can build at once.
# DRIVER_CERT=FILE is the certificate that signs our btrfs driver (default: the lab's test certificate).
set -euo pipefail

VERSION="${1:?usage: build-quibble.sh master|pr144}"
case "$VERSION" in
master) COMMIT=7402412 ;;
pr144) COMMIT=c830ce7 ;;
*) echo "version must be master or pr144" >&2; exit 1 ;;
esac
. "$(dirname "$0")/../../tools/lab/env.sh"
CACHE="$LAB/cache"
SRC="$CACHE/quibble-src-$VERSION${BUILD:+-$BUILD}"
OUT="$LAB/quibble/$VERSION${BUILD:+-$BUILD}"

# Only gnu-efi's headers are needed, so take them from its source instead of a package.
GNU_EFI="$CACHE/gnu-efi-4.0.4"
if [ ! -d "$GNU_EFI" ]; then
    git -c advice.detachedHead=false clone -q --depth 1 --branch 4.0.4 https://github.com/ncroxon/gnu-efi "$GNU_EFI.part"
    [ "$(git -C "$GNU_EFI.part" rev-parse HEAD)" = 37cd8f069bde6715eebdc5e38a8f15ee6de5edcf ] || die "gnu-efi 4.0.4 has moved"
    mv "$GNU_EFI.part" "$GNU_EFI"
fi
EFI="$GNU_EFI/inc"

# The loader trusts Microsoft's root for Windows, and DRIVER_CERT for our btrfs driver.
DRIVER_CERT="${DRIVER_CERT:-$LAB/cache/test-signing/cert.pem}"
[ -f "$DRIVER_CERT" ] || die "no certificate for our driver at $DRIVER_CERT: run system/driver/build.sh, or set DRIVER_CERT"
"$ROOT/system/bootloader/keys/check-driver-cert.sh" "$DRIVER_CERT"

use_mbedtls

if [ ! -d "$SRC" ]; then
    git clone -q https://github.com/maharmstone/quibble "$SRC"
    git -C "$SRC" fetch -q origin pull/144/head
    git -C "$SRC" checkout -q "$COMMIT"
    git -C "$SRC" submodule update -q --init --recursive
fi

# Selawik is Microsoft's free font with the measures of Segoe UI, the font of Windows.
fetch https://github.com/microsoft/Selawik/releases/download/1.01/Selawik_Release.zip \
    3f62c51e05e3b5a1e6241cf92a371f0be2ea1183aa87b30718bbd40832a8d423 "$CACHE/selawik-1.01.zip"
python3 -I -m zipfile -e "$CACHE/selawik-1.01.zip" "$CACHE/selawik"
cp "$CACHE"/selawik/{selawk,selawksb}.ttf "$SRC/"

# Our fixes on top of upstream. Start from clean sources, so a changed patch applies too.
git -C "$SRC" checkout -q -- src CMakeLists.txt
git -C "$SRC/btrfs" checkout -q -- src
cp "$ROOT"/system/bootloader/{picker.cpp,hivelog.cpp,hivelog.h,sigcheck.cpp,sigcheck.h,sigload.cpp,sigload.h,mbedtls-config.h} "$SRC/src/"
"$ROOT/system/bootloader/keys/embed.py" "$ROOT"/system/bootloader/keys/*.pem "$DRIVER_CERT" >"$SRC/src/sigkeys.cpp"
for patch in "$ROOT"/system/bootloader/patches/*.patch; do
    git -C "$SRC" apply -C1 "$patch"
done

mkdir -p "$SRC/build" "$OUT"
x86_64-w64-mingw32-gcc -O2 -ffreestanding -fno-builtin -Wall -c "$ROOT/system/bootloader/compat.c" -o "$SRC/build/compat.o"
flags="-isystem $EFI -isystem $EFI/x86_64"
cmake -S "$SRC" -B "$SRC/build" -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="$SRC/mingw-amd64.cmake" -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_POLICY_VERSION_MINIMUM=3.5 -DMBEDTLS_DIR="$MBEDTLS" \
    -DCMAKE_C_FLAGS="$flags" -DCMAKE_CXX_FLAGS="$flags" \
    -DCMAKE_EXE_LINKER_FLAGS_RELEASE=-nostdlib \
    -DCMAKE_CXX_STANDARD_LIBRARIES="$SRC/build/compat.o -lgcc" >"$SRC/build.log" 2>&1
ninja -j6 -C "$SRC/build" quibble btrfs >>"$SRC/build.log" 2>&1 || { tail -20 "$SRC/build.log" >&2; exit 1; }

for f in "$SRC/build/quibble.efi" "$SRC/build/btrfs/btrfs.efi"; do
    if x86_64-w64-mingw32-objdump -p "$f" | grep -q 'DLL Name'; then
        echo "$f imports a DLL, so the firmware cannot load it" >&2
        exit 1
    fi
    cp "$f" "$OUT/"
done
echo "Built Quibble $VERSION ($COMMIT) in $OUT"
