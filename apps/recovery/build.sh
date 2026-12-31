#!/usr/bin/env bash
# Builds wob-snapshot.exe, which takes and manages snapshots inside Windows, in the installer's container.
# Usage: apps/recovery/build.sh OUT.exe
# WOB_VERSION=1.2.3 is the version of the release. Without it, the program says that it has none.
set -euo pipefail
OUT="$(realpath "${1:?usage: build.sh OUT.exe}")"
. "$(dirname "$0")/../../tools/lab/env.sh"
CACHE="$LAB/cache/installer"
mkdir -p "$CACHE/cargo"
docker build -q -t lab-installer - <"$ROOT/apps/installer/Dockerfile" >/dev/null
docker run --rm -i --cpus 8 --memory 6g --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo -e WOB_VERSION \
    -v "$CACHE/cargo:/cargo" -v "$ROOT:/repo" -w /repo lab-installer \
    cargo build --quiet --release --locked -p wob-snapshot --target x86_64-pc-windows-gnu
cp "$ROOT/target/x86_64-pc-windows-gnu/release/wob-snapshot.exe" "$OUT"
