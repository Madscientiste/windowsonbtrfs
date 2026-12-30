#!/usr/bin/env bash
# Build the WinBtrfs driver with our fixes, signed with a test certificate made on this machine.
# Usage: system/driver/build.sh
# Output: .lab/winbtrfs/btrfs.sys
# BUILD=NAME keeps a build apart, in .lab/winbtrfs-NAME/, so two people can build at once.
# DEFINE=NAME builds with that macro set, such as TXF_TEST (docs/transactions.md) or SLOW_REMOVAL=10 (tests/README.md).
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
OUT="$LAB/winbtrfs${BUILD:+-$BUILD}"
mkdir -p "$OUT" "$LAB/cache/test-signing"

# By its number: a build of another checkout can give the name to its own image meanwhile.
image="$(docker build -q -t lab-winbtrfs "$ROOT/system/driver")"
docker run --rm --network none --cpus 4 --memory 4g --user "$(id -u):$(id -g)" -e "DEFINE=${DEFINE:+-D$DEFINE}" \
    -v "$ROOT/system/driver:/src:ro" -v "$ROOT/system/driver/core:/repo/system/driver/core:ro" \
    -v "$ROOT/crates:/repo/crates:ro" -e CARGO_HOME=/tmp/cargo -v "$OUT:/out" \
    -v "$LAB/cache/test-signing:/key" "$image" bash -euc '
    mkdir /tmp/made
    /src/ntfs-checks.py header >/tmp/made/ntfs-checks.h
    cd /repo/system/driver/core
    cargo build --quiet --release --offline --locked --target x86_64-pc-windows-gnu --target-dir /tmp/core
    cbindgen --quiet --config cbindgen.toml src/lib.rs -o /tmp/made/core.h
    core=/tmp/core/x86_64-pc-windows-gnu/release/libdriver_core.a
    /src/core/check.sh "$core"
    cmake -S /src -B /tmp/build -G Ninja -DCMAKE_TOOLCHAIN_FILE=/src/clang.cmake \
        -DCMAKE_BUILD_TYPE=Release -DWITH_TEST=OFF "-DCORE_LIBRARY=$core" \
        "-DCMAKE_C_FLAGS=-fms-extensions -fasync-exceptions -I/usr/share/mingw-w64/include/ddk -I/tmp/made -include /src/compat.h $DEFINE" >/dev/null
    ninja -C /tmp/build btrfs.sys >/tmp/build.log 2>&1 || { grep -A8 "error:\|undefined reference\|bin/ld:" /tmp/build.log | head -60; tail -n 4 /tmp/build.log | cut -c1-1500; exit 1; }
    # Rust brings its own copy of small helpers that GCC has too. The driver takes the ones of GCC.
    ! grep -o "libdriver_core\.a([^)]*)" /tmp/build/btrfs.map | grep -v "(driver_core-" || { echo "error: the driver holds helpers of the Rust compiler" >&2; exit 1; }
    if [ ! -f /key/key.pem ]; then
        openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=Windows on btrfs lab" \
            -addext extendedKeyUsage=codeSigning -keyout /key/key.pem -out /key/cert.pem 2>/dev/null
    fi
    osslsigncode sign -ph -h sha256 -certs /key/cert.pem -key /key/key.pem \
        -in /tmp/build/btrfs.sys -out /tmp/btrfs.sys
    cp /tmp/btrfs.sys /out/'
echo "Built $OUT/btrfs.sys"
