#!/usr/bin/env bash
# Build `btrfs check` 7.3 with a fix: it called a disk broken when a snapshot held a file that was
# deleted while a program still had it open. It then also skipped the checks that come after.
# Usage: tools/lab/btrfs-progs/build.sh
# Output: .lab/tools/btrfs-progs-lab/btrfs, a static binary that tools/lab/check-disk.sh uses
set -euo pipefail
. "$(dirname "$0")/../env.sh"
OUT="$LAB/tools/btrfs-progs-lab"
mkdir -p "$OUT"
docker run --rm --cpus 6 --memory 4g -v "$OUT:/out" -v "$ROOT/tools/lab/btrfs-progs/patches:/patches:ro" \
    -e OWNER="$(id -u):$(id -g)" debian:trixie bash -euc '
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends ca-certificates git gcc make autoconf automake pkg-config \
        libblkid-dev uuid-dev zlib1g-dev libzstd-dev liblzo2-dev libudev-dev >/dev/null 2>&1
    git -c advice.detachedHead=false clone -q --depth 1 --branch v7.3 https://github.com/kdave/btrfs-progs /src
    cd /src
    git apply /patches/*.patch
    ./autogen.sh >/dev/null
    ./configure --disable-documentation --disable-convert --disable-python --disable-zoned --disable-backtrace >/dev/null 2>&1
    make -j6 btrfs.static >/tmp/log 2>&1 || { tail -n 20 /tmp/log; exit 1; }
    install -o "${OWNER%:*}" -g "${OWNER#*:}" btrfs.static /out/btrfs'
echo "Built $OUT/btrfs"
