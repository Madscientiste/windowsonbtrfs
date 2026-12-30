#!/usr/bin/env bash
# Build Ntfs2btrfs, which converts an NTFS partition to btrfs in place.
# Usage: tools/converter/build.sh
# Output: .lab/tools/ntfs2btrfs/ntfs2btrfs, a static binary
# BUILD=NAME keeps a build apart, in .lab/tools/ntfs2btrfs-NAME/, so two people can build at once.
#
# It builds in a container: Ubuntu 22.04's CMake is too old for it, and so is GCC 14.
set -euo pipefail
. "$(dirname "$0")/../lab/env.sh"
OUT="$LAB/tools/ntfs2btrfs${BUILD:+-$BUILD}"
mkdir -p "$OUT"
docker run --rm --name "lab-ntfs2btrfs${BUILD:+-$BUILD}" --cpus 4 --memory 4g -v "$OUT:/out" \
    -v "$ROOT/tools/converter/patches:/patches:ro" -e OWNER="$(id -u):$(id -g)" gcc:15 bash -euc '
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends ca-certificates git cmake ninja-build \
        pkg-config zlib1g-dev liblzo2-dev libzstd-dev libfmt-dev >/dev/null
    git -c advice.detachedHead=false clone -q --depth 1 --branch 20260810 \
        https://github.com/maharmstone/ntfs2btrfs /src
    git -C /src apply /patches/*.patch
    echo "set(CMAKE_FIND_LIBRARY_SUFFIXES .a)" >/static.cmake
    cmake -S /src -B /build -G Ninja -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_PROJECT_INCLUDE=/static.cmake -DCMAKE_EXE_LINKER_FLAGS=-static
    ninja -C /build
    install -o "${OWNER%:*}" -g "${OWNER#*:}" /build/ntfs2btrfs /out/'
echo "Built $OUT/ntfs2btrfs"
