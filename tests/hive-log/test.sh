#!/usr/bin/env bash
# Runs our boot loader's registry repair on Linux, without a VM: once for real, then on damaged copies.
# Usage: tests/hive-log/test.sh DISK.qcow2
#   DISK: a lab VM that was stopped dead, for example the vm/disk.qcow2 of a registry-cut or power-cut run
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
DISK="${1:?usage: test.sh DISK.qcow2}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
g++ -std=c++20 -g -O2 -Wall -Wextra -fsanitize=address,undefined "$HERE/main.cpp" "$ROOT/system/bootloader/src/start/hivelog.cpp" -o "$TMP/test"
"$ROOT/tools/lab/check-disk.sh" "$DISK" btrfs restore -i \
    --path-regex '^/(|Windows(|/System32(|/config(|/SYSTEM(|\.LOG1|\.LOG2)))))$' {} "$TMP" >/dev/null
hive="$TMP/Windows/System32/config/SYSTEM"
"$TMP/test" replay "$hive" "$hive.LOG1" "$hive.LOG2" "$TMP/repaired"
"$TMP/test" fuzz "$hive" "$hive.LOG1" "$hive.LOG2" 300
echo PASS
