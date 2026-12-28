#!/usr/bin/env bash
# Builds wob-resize.exe for Windows, in the installer's container.
# Usage: apps/resize/build.sh
# Output: target/x86_64-pc-windows-gnu/release/wob-resize.exe
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
CACHE="$LAB/cache/installer"
mkdir -p "$CACHE/cargo"
docker build -q -t lab-installer - <"$ROOT/apps/installer/Dockerfile" >/dev/null
docker run --rm -i --cpus 8 --memory 6g --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo \
    -v "$CACHE/cargo:/cargo" -v "$ROOT:/repo" -w /repo lab-installer \
    cargo build --quiet --release --locked -p wob-resize --target x86_64-pc-windows-gnu
echo "Built $ROOT/target/x86_64-pc-windows-gnu/release/wob-resize.exe"
