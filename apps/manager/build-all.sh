#!/usr/bin/env bash
# Makes the folder that goes to C:\Program Files\Windows on btrfs: all our programs and their licences.
# Usage: apps/manager/build-all.sh OUTDIR
# apps/setup/build.sh makes one file of it, for people.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
OUT="${1:?usage: build-all.sh OUTDIR}"
mkdir -p "$OUT"
tag="$(git -C "$ROOT" describe --exact-match --tags --match 'v*' 2>/dev/null)" && export WOB_VERSION="${tag#v}"
"$HERE/../recovery/build.sh" "$OUT/wob-snapshot.exe"
"$HERE/build.sh" "$OUT"
"$HERE/../installer/licences.sh" "$OUT/licences" programs
"$HERE/../setup/build.sh" "$OUT/wob-setup.exe" --empty
