#!/usr/bin/env bash
# Build Quibble (quibble.efi) and its btrfs reader (btrfs.efi) on Linux.
# Usage: lab/build-quibble.sh master|pr144
#   master: upstream, boots up to Windows 10 22H2
#   pr144:  upstream pull request 144, adds Windows 11 24H2
# Output: .lab/quibble/<version>/
set -euo pipefail

VERSION="${1:?usage: build-quibble.sh master|pr144}"
case "$VERSION" in
master) COMMIT=7402412 ;;
pr144) COMMIT=c830ce7 ;;
*) echo "version must be master or pr144" >&2; exit 1 ;;
esac
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="$ROOT/.lab/cache"
SRC="$CACHE/quibble-src-$VERSION"
OUT="$ROOT/.lab/quibble/$VERSION"

# The UEFI headers come from Arch's gnu-efi package, unpacked here instead of installed.
if [ ! -d "$CACHE/gnu-efi/usr/include/efi" ]; then
    mkdir -p "$CACHE/gnu-efi"
    curl -sfL "$(pacman -Sp gnu-efi | tail -1)" | bsdtar -xf - -C "$CACHE/gnu-efi"
fi
EFI="$CACHE/gnu-efi/usr/include/efi"

if [ ! -d "$SRC" ]; then
    git clone -q https://github.com/maharmstone/quibble "$SRC"
    git -C "$SRC" fetch -q origin pull/144/head
    git -C "$SRC" checkout -q "$COMMIT"
    git -C "$SRC" submodule update -q --init --recursive
fi

mkdir -p "$SRC/build" "$OUT"
x86_64-w64-mingw32-gcc -O2 -ffreestanding -fno-builtin -Wall -c "$ROOT/lab/quibble/compat.c" -o "$SRC/build/compat.o"
flags="-isystem $EFI -isystem $EFI/x86_64"
cmake -S "$SRC" -B "$SRC/build" -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="$SRC/mingw-amd64.cmake" -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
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
