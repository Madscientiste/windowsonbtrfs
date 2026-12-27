#!/usr/bin/env bash
# Build the WinBtrfs driver with our fixes, signed with a test certificate made on this machine.
# Usage: lab/build-winbtrfs.sh
# Output: .lab/winbtrfs/btrfs.sys. Windows only loads it in test mode, with Secure Boot off.
set -euo pipefail
. "$(dirname "$0")/env.sh"
OUT="$LAB/winbtrfs"
SRC="$LAB/cache/winbtrfs-src"
mkdir -p "$OUT" "$LAB/cache/test-signing"
[ -d "$SRC" ] || git -c advice.detachedHead=false clone -q --depth 1 --branch v1.10 https://github.com/maharmstone/btrfs "$SRC"
[ "$(git -C "$SRC" rev-parse HEAD)" = a0648190b4b238ebc016ce247d91ccc814a8633b ] || die "WinBtrfs v1.10 has moved"
git -C "$SRC" submodule update -q --init --depth 1
# Start from clean sources, so a changed patch applies too.
git -C "$SRC" checkout -q -- src
for patch in "$ROOT"/lab/winbtrfs/patches/*.patch; do
    git -C "$SRC" apply "$patch"
done

docker build -q -t lab-winbtrfs "$ROOT/lab/winbtrfs" >/dev/null
docker run --rm --network none --cpus 4 --memory 4g --user "$(id -u):$(id -g)" \
    -v "$SRC:/src:ro" -v "$OUT:/out" -v "$ROOT/lab/winbtrfs/compat.h:/compat.h:ro" \
    -v "$LAB/cache/test-signing:/key" lab-winbtrfs bash -euc '
    cmake -S /src -B /tmp/build -G Ninja -DCMAKE_TOOLCHAIN_FILE=/src/mingw-amd64.cmake \
        -DCMAKE_BUILD_TYPE=Release -DWITH_TEST=OFF \
        "-DCMAKE_C_FLAGS=-I/usr/share/mingw-w64/include/ddk -include /compat.h" >/dev/null
    ninja -C /tmp/build btrfs.sys >/tmp/build.log 2>&1 || { grep -A8 "error:\|undefined reference" /tmp/build.log | head -60; exit 1; }
    if [ ! -f /key/key.pem ]; then
        openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=Windows on btrfs lab" \
            -addext extendedKeyUsage=codeSigning -keyout /key/key.pem -out /key/cert.pem 2>/dev/null
    fi
    osslsigncode sign -ph -h sha256 -certs /key/cert.pem -key /key/key.pem \
        -in /tmp/build/btrfs.sys -out /tmp/btrfs.sys
    cp /tmp/btrfs.sys /out/'
echo "Built $OUT/btrfs.sys"
