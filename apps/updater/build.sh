#!/usr/bin/env bash
# Builds wob-update.exe, which finds new versions inside Windows, in the installer's container.
# Usage: apps/updater/build.sh OUT.exe
# WOB_VERSION=1.2.3 is the version of the release. Without it, the program knows none and gets no updates.
# TESTS=1 builds its own tests instead, for tests/loader-update.
# tests/update also sets WOB_UPDATE_TEST_KEY and WOB_UPDATE_TEST_SERVER.
set -euo pipefail
OUT="$(realpath "${1:?usage: build.sh OUT.exe}")"
. "$(dirname "$0")/../../tools/lab/env.sh"
CACHE="$LAB/cache/installer"
mkdir -p "$CACHE/cargo"
docker build -q -t lab-installer - <"$ROOT/apps/installer/Dockerfile" >/dev/null
cargo=(cargo build)
[ -z "${TESTS:-}" ] || cargo=(cargo test --no-run)
docker run --rm -i --cpus 8 --memory 6g --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo \
    -e WOB_VERSION -e WOB_UPDATE_TEST_KEY -e WOB_UPDATE_TEST_SERVER \
    -v "$CACHE/cargo:/cargo" -v "$ROOT:/repo" -w /repo lab-installer \
    "${cargo[@]}" --release --locked -p wob-update --target x86_64-pc-windows-gnu 2>&1 | tee "$OUT.log" >&2
made=target/x86_64-pc-windows-gnu/release/wob-update.exe
[ -z "${TESTS:-}" ] || made="$(sed -n 's/^ *Executable .*(\(.*\))$/\1/p' "$OUT.log")"
rm "$OUT.log"
cp "$ROOT/$made" "$OUT"
