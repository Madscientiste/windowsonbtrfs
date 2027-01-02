#!/usr/bin/env bash
# Tests how wob-update.exe finds a new version. A small server in the VM plays GitHub, and a throwaway key signs.
# Passes when it finds only the releases with a right signature, asks once a day, and sends no more than a plain request.
# Usage: tests/update/test.sh VM      (a VM from tools/lab/update-driver.sh)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-update}"
mkdir -p "$RUN/job"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cp "$HERE"/job/*.ps1 "$HERE/../snapshot-attack/job/tool.ps1" "$RUN/job/"

key="$("$HERE/sign.py" key "$TMP/key.pem")"
"$HERE/sign.py" key "$TMP/other.pem" >/dev/null
WOB_VERSION=0.1.0 WOB_UPDATE_TEST_KEY="$key" WOB_UPDATE_TEST_SERVER=8080 "$ROOT/apps/updater/build.sh" "$RUN/job/wob-update.exe"
WOB_UPDATE_TEST_KEY="" "$ROOT/apps/updater/build.sh" "$RUN/job/no-key.exe"

# release VERSION KEY TEXT [FOLDER]: a release as the server gives it.
release() {
    local to="$RUN/job/${4:-releases/v$1}"
    mkdir -p "$to"
    jq -n --arg version "$1" --arg text "$3" '{product: "Windows on btrfs", $version, changes: [$text],
        files: (["btrfs.sys", "wob-manager.exe", "wob-setup.exe", "wob-snapshot.exe", "wob-update.exe"] | map({name: ., size: 1000, sha256: ""}))}' >"$to/update.json"
    "$HERE/sign.py" sign "$TMP/$2.pem" "$to/update.json"
}
release 0.1.0 key 'The first one.'
release 0.2.0 key 'Copying small files is faster.'
release 0.3.0 key 'The window shows updates.'
release 0.4.0 other 'From someone else.'

# The first one again, as a release with programs that an older updater left out.
release 0.1.0 key 'With more programs.' more
for name in wob-logs wob-resize; do
    echo "the program $name" >"$RUN/job/more/$name.exe"
    jq --arg name "$name.exe" --argjson size "$(stat -c %s "$RUN/job/more/$name.exe")" \
        --arg sha256 "$(sha256sum <"$RUN/job/more/$name.exe" | cut -d' ' -f1)" '.files += [$ARGS.named]' "$RUN/job/more/update.json" >"$TMP/more.json"
    mv "$TMP/more.json" "$RUN/job/more/update.json"
done
"$HERE/sign.py" sign "$TMP/key.pem" "$RUN/job/more/update.json"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
tr -d '\r' <"$RUN/vm/out/results.txt" | tee "$RUN/results.txt"
grep -qx 'all done' "$RUN/results.txt" || die "FAIL: the test did not finish, see $RUN/vm.log"
! grep -q '^FAIL' "$RUN/results.txt" || die "FAIL: see above"
echo "PASS: only releases with a right signature count, and it asks once a day"
