#!/usr/bin/env bash
# Installs WSL 2 and Docker Desktop in a throwaway Windows, runs Linux and a container, and restarts in between.
# Passes when every step works, the files in both are whole, and the btrfs disk is clean.
# Usage: tests/wsl/test.sh VM      (run it on an NTFS VM too, to compare)
# The host downloads about 1.5 GB once, into .lab/cache/wsl. The VM has no internet.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-wsl}"
FILES="$LAB/cache/wsl"
mkdir -p "$RUN" "$FILES"
DOCKER_SUM=a5e299131c9c53d60f3f752b162078945eb5faf6eedcf0be20a214c6e6cea444
fetch https://github.com/microsoft/WSL/releases/download/3.0.5/wsl.3.0.5.0.x64.msi \
    2313efc5873e3f8552f42e77f950fabd913c0289078fa89d2100f3421a525eaa "$FILES/wsl.msi"
fetch https://releases.ubuntu.com/26.04.1/ubuntu-26.04.1-wsl-amd64.wsl \
    48d56724b5c8e60f24893e83e73bbb58c60b3ca22fba3da977075420acd54104 "$FILES/ubuntu.wsl"
fetch "https://desktop.docker.com/win/main/amd64/245822/Docker%20Desktop%20Installer.exe" "$DOCKER_SUM" "$FILES/docker-desktop.exe"
if [ ! -f "$FILES/images.tar" ]; then
    docker pull -q alpine:3.22 >/dev/null
    docker save -o "$FILES/images.tar" alpine:3.22
fi
if [ ! -f "$FILES/files.iso" ]; then
    genisoimage -quiet -udf -J -allow-limited-size -V WSLFILES -o "$FILES/files.iso.part" \
        "$FILES"/{wsl.msi,ubuntu.wsl,docker-desktop.exe,images.tar}
    mv "$FILES/files.iso.part" "$FILES/files.iso"
fi

MEM="${MEM:-8G}" NESTED=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" "$FILES/files.iso" >"$RUN/vm.log" 2>&1 &
pid=$!
shots=0
while kill -0 "$pid" 2>/dev/null; do
    mapfile -t names < <(sed -n 's/^SHOT \([^\r]*\).*/\1/p' "$RUN/vm/serial.log" 2>/dev/null)
    while [ "$shots" -lt "${#names[@]}" ]; do
        "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/$((shots + 1))-${names[$shots]}.png" || true
        shots=$((shots + 1))
    done
    sleep 1
done
wait "$pid" || die "the run did not finish; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" | tee "$RUN/results.txt"
grep -qx finished "$RUN/results.txt" || die "FAIL: the job stopped early; see $RUN/vm/out"
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
! grep -q '^FAILED' "$RUN/results.txt" || die "FAIL: see the steps above, and the screenshots in $RUN"
echo "PASS: Linux and Docker work, and their files are whole after the restarts"
