#!/usr/bin/env bash
# Build the WinBtrfs driver with our fixes, signed with a test certificate made on this machine.
# Usage: system/driver/build.sh                  our fixes
#        system/driver/build.sh --experimental   adds system/driver/experimental/, into .lab/winbtrfs-experimental/
# Output: .lab/winbtrfs/btrfs.sys
# BUILD=NAME keeps a build apart, in .lab/winbtrfs-NAME/, so two people can build at once.
# DEFINE=NAME builds with that macro set, such as TXF_TEST: see docs/transactions.md.
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
OUT="$LAB/winbtrfs${BUILD:+-$BUILD}"
shopt -s nullglob # system/driver/experimental/ can be empty
patches=("$ROOT"/system/driver/patches/*.patch)
if [ "${1:-}" = --experimental ]; then
    OUT+=-experimental
    patches+=("$ROOT"/system/driver/experimental/*.patch)
fi
SRC="$LAB/cache/winbtrfs-src${BUILD:+-$BUILD}"
mkdir -p "$OUT" "$LAB/cache/test-signing"
[ -d "$SRC" ] || git -c advice.detachedHead=false clone -q --depth 1 --branch v1.10 https://github.com/maharmstone/btrfs "$SRC"
[ "$(git -C "$SRC" rev-parse HEAD)" = a0648190b4b238ebc016ce247d91ccc814a8633b ] || die "WinBtrfs v1.10 has moved"
git -C "$SRC" submodule update -q --init --depth 1
# Start from clean sources, so a changed patch applies too.
git -C "$SRC" checkout -q -- .
git -C "$SRC" clean -fdq -- src
for patch in "${patches[@]}"; do
    git -C "$SRC" apply "$patch"
done
cp "$ROOT"/system/driver/src/* "$SRC/src/"

docker build -q -t lab-winbtrfs "$ROOT/system/driver" >/dev/null
docker run --rm --network none --cpus 4 --memory 4g --user "$(id -u):$(id -g)" -e "DEFINE=${DEFINE:+-D$DEFINE}" \
    -v "$SRC:/src:ro" -v "$OUT:/out" -v "$ROOT/system/driver:/driver:ro" \
    -v "$LAB/cache/test-signing:/key" lab-winbtrfs bash -euc '
    mkdir /tmp/made
    /driver/ntfs-checks.py header >/tmp/made/ntfs-checks.h
    cmake -S /src -B /tmp/build -G Ninja -DCMAKE_TOOLCHAIN_FILE=/driver/clang.cmake \
        -DCMAKE_BUILD_TYPE=Release -DWITH_TEST=OFF \
        "-DCMAKE_C_FLAGS=-fms-extensions -fasync-exceptions -I/usr/share/mingw-w64/include/ddk -I/tmp/made -include /driver/compat.h $DEFINE" >/dev/null
    ninja -C /tmp/build btrfs.sys >/tmp/build.log 2>&1 || { grep -A8 "error:\|undefined reference\|bin/ld:" /tmp/build.log | head -60; tail -n 4 /tmp/build.log | cut -c1-1500; exit 1; }
    if [ ! -f /key/key.pem ]; then
        openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=Windows on btrfs lab" \
            -addext extendedKeyUsage=codeSigning -keyout /key/key.pem -out /key/cert.pem 2>/dev/null
    fi
    osslsigncode sign -ph -h sha256 -certs /key/cert.pem -key /key/key.pem \
        -in /tmp/build/btrfs.sys -out /tmp/btrfs.sys
    cp /tmp/btrfs.sys /out/'
echo "Built $OUT/btrfs.sys"
