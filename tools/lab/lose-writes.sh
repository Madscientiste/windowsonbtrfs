#!/usr/bin/env bash
# Gives a stopped VM the disk it would have after a real power cut: every write that was not flushed can be lost.
# Usage: tools/lab/lose-writes.sh RUNDIR [SEED [ENTRY]]
#   RUNDIR: a run made with RECORD=1. Its disk.qcow2 is replaced.
#   ENTRY:  cut after this entry of the log, instead of at its end. The new disk is then RUNDIR/cut-ENTRY.qcow2, and
#           disk.qcow2 stays, so one recording can be cut in many places.
set -euo pipefail
. "$(dirname "$0")/env.sh"
tell_trouble
RUN="${1:?usage: lose-writes.sh RUNDIR [SEED [ENTRY]]}"
SEED="${2:-1}"
NEW="$RUN/cut-${3:-end}.qcow2"
[ -f "$RUN/writes.raw" ] || die "$RUN has no writes.raw: run the VM with RECORD=1"
before="$(qemu-img info -U --output=json "$RUN/disk.qcow2" | python3 -I -c 'import json, sys; print(json.load(sys.stdin)["full-backing-filename"])')"
TMP="$(mktemp -d)"
DAEMON=
trap '[ -z "$DAEMON" ] || { kill "$DAEMON"; wait "$DAEMON" || true; }; rm -rf "$TMP"' EXIT
qemu-img create -q -f qcow2 -b "$before" -F qcow2 "$NEW"
size="$(qemu-img info -U --output=json "$NEW" | python3 -I -c 'import json, sys; print(json.load(sys.stdin)["virtual-size"])')"
touch "$TMP/disk"
without_place qemu-storage-daemon \
    --blockdev "driver=file,node-name=file,filename=$NEW" \
    --blockdev driver=qcow2,node-name=disk,file=file,detect-zeroes=unmap,discard=unmap \
    --export "type=fuse,id=e,node-name=disk,mountpoint=$TMP/disk,writable=on" >"$TMP/log" 2>&1 &
DAEMON=$!
for _ in $(seq 50); do
    [ "$(stat -c %s "$TMP/disk")" != "$size" ] || break
    sleep 0.1
done
[ "$(stat -c %s "$TMP/disk")" = "$size" ] || { cat "$TMP/log" >&2; die "QEMU did not show the disk"; }
python3 -I "$ROOT/tools/lab/lose-writes.py" cut "$RUN/writes.raw" "$TMP/disk" "$SEED" ${3:+"$3"}
kill "$DAEMON"
wait "$DAEMON" || true
DAEMON=
[ -n "${3:-}" ] || mv "$NEW" "$RUN/disk.qcow2"
