#!/usr/bin/env bash
# Makes the folder that goes to C:\Program Files\Windows on btrfs: both programs, their licences, and setup.ps1.
# Usage: apps/manager/build-all.sh [OUTDIR]     (.lab/manager by default)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
OUT="${1:-$LAB/manager}"
mkdir -p "$OUT"
"$HERE/../recovery/build.sh" "$OUT/wob-snapshot.exe"
"$HERE/build.sh" "$OUT"
"$HERE/../installer/licences.sh" "$OUT/licences" programs
cp "$HERE/setup.ps1" "$OUT/"
