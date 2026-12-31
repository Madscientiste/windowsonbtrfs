#!/usr/bin/env bash
# Builds wob-update.exe, which finds new versions inside Windows, in the installer's container.
# Usage: apps/updater/build.sh OUT.exe
# WOB_VERSION=1.2.3 is the version of the release. Without it, the program knows none and gets no updates.
# tests/update also sets WOB_UPDATE_TEST_KEY and WOB_UPDATE_TEST_SERVER.
set -euo pipefail
OUT="$(realpath "${1:?usage: build.sh OUT.exe}")"
. "$(dirname "$0")/../../tools/lab/env.sh"
CACHE="$LAB/cache/installer"
mkdir -p "$CACHE/cargo"
docker build -q -t lab-installer - <"$ROOT/apps/installer/Dockerfile" >/dev/null
docker run --rm -i --cpus 8 --memory 6g --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo \
    -e WOB_VERSION -e WOB_UPDATE_TEST_KEY -e WOB_UPDATE_TEST_SERVER \
    -v "$CACHE/cargo:/cargo" -v "$ROOT:/repo" -w /repo lab-installer \
    cargo build --quiet --release --locked -p wob-update --target x86_64-pc-windows-gnu
cp "$ROOT/target/x86_64-pc-windows-gnu/release/wob-update.exe" "$OUT"
