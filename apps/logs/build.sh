#!/usr/bin/env bash
# Builds wob-logs.exe for Windows, in the installer's container.
# Usage: apps/logs/build.sh
# Output: target/x86_64-pc-windows-gnu/release/wob-logs.exe
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
CACHE="$LAB/cache/installer"
mkdir -p "$CACHE/cargo"
docker build -q -t lab-installer - <"$ROOT/apps/installer/Dockerfile" >/dev/null
docker run --rm -i --cpus 8 --memory 6g --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo \
    -v "$CACHE/cargo:/cargo" -v "$ROOT:/repo" -w /repo lab-installer \
    cargo build --quiet --release --locked -p wob-logs-app --target x86_64-pc-windows-gnu
echo "Built $ROOT/target/x86_64-pc-windows-gnu/release/wob-logs.exe"
