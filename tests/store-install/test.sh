#!/usr/bin/env bash
# Store install test: installs Windows Terminal Preview from its package file, without internet.
# Windows checks each file of a package at install, and keeps the result in a kernel mark on the file.
# The package must install, carry those marks, and keep them over a restart.
# Usage: tests/store-install/test.sh VM   (run it on the NTFS VM too: both must pass)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-store-install}"
NAME=Microsoft.WindowsTerminalPreview_1.26.3552.0_8wekyb3d8bbwe.msixbundle
SUM=425d421307449ca79ab71a604ea7b32f546b67bb455e6e4d9ec5b1b0b0b6f1f0
CACHE="$LAB/cache/store-install/$NAME"
mkdir -p "$RUN" "$(dirname "$CACHE")"
serial() { tr -d '\r' <"$RUN/vm/serial.log"; }

if [ ! -f "$CACHE" ]; then
    curl -sSfL -o "$CACHE.new" "https://github.com/microsoft/terminal/releases/download/v1.26.3552.0/$NAME"
    mv "$CACHE.new" "$CACHE"
fi
echo "$SUM  $CACHE" | sha256sum -c --quiet || die "the package in $CACHE is not the expected one"
cp -r "$HERE/job" "$RUN/job"
cp "$CACHE" "$RUN/job/package.msixbundle"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || die "FAIL: the first run broke, see $RUN/vm.log"
serial >"$RUN/first.txt" # the second run starts a new serial log
grep -aq '^STORE done' "$RUN/first.txt" || die "FAIL: the first run did not finish"

mdel -i "$RUN/vm/job.img@@1M" ::/job/done # or Windows skips the job
echo check | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/check.txt
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || die "FAIL: the second run broke, see $RUN/vm.log"
serial | grep -aq '^STORE done' || die "FAIL: the second run did not finish"

{ cat "$RUN/first.txt"; serial; } | grep -a '^STORE \(PASS\|FAIL\|NOTE\)' | tee "$RUN/results.txt"
! grep -q '^STORE FAIL' "$RUN/results.txt" || die "FAIL: $(grep -c '^STORE FAIL' "$RUN/results.txt") checks failed"
echo "PASS: $(grep -c '^STORE PASS' "$RUN/results.txt") checks"
