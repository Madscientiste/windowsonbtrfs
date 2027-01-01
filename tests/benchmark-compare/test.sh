#!/usr/bin/env bash
# Compares two results with tests/benchmark/compare.ps1, in PowerShell on Linux.
# Passes when only what lost more than 10 percent is marked, and another disk, power or memory integrity state gives a warning.
# Usage: tests/benchmark-compare/test.sh
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# result FILE PLUGGED_IN MEMORY_INTEGRITY CREATE DELETE LIST START, on the disk $DISK
result() {
    printf '{"system": "NTFS", "disk": "'"${DISK:-one}"'", "date": "2026-12-31 12:00", "plugged_in": %s, "memory_integrity": %s, "windows": "26300.1",
        "results": {"create (per s)": %s, "delete (per s)": %s, "list (ms)": %s, "start (ms)": %s}}' "${@:2}" >"$TMP/$1.json"
}
result old true false 1000 1000 10 100
result new true false 899 901 11.2 110 # slower, just good enough, slower, just good enough
result battery false false 1000 1000 10 100
result integrity true true 2000 1000 5 100
DISK=other result disk true false 1000 1000 10 100

image="wob-check:$(sha256sum "$ROOT/tools/check/Dockerfile" | cut -c 1-12)"
docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" - <"$ROOT/tools/check/Dockerfile" >/dev/null
# says NEW LINE...: the comparison marks exactly these lines.
says() {
    local said
    docker run --rm --network none --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$TMP:/t:ro" -v "$ROOT/tests/benchmark:/b:ro" "$image" \
        pwsh -NoProfile -File /b/compare.ps1 /t/old.json "/t/$1.json" >"$TMP/said" 2>&1 || die "FAIL: $(cat "$TMP/said")"
    said="$(sed -n 's/^WARNING: \([a-z_]*\) .*/warning \1/p; s/ *(.*SLOWER$/ slower/p' "$TMP/said")"
    [ "$said" = "$(printf '%s\n' "${@:2}")" ] || die "FAIL: old against $1 said: $(cat "$TMP/said")"
}
says new "create slower" "list slower"
cat "$TMP/said"
says battery "warning plugged_in"
says integrity "warning memory_integrity"
says disk "warning disk"
echo "PASS: only what became slower is marked, and another state of the computer gives a warning"
