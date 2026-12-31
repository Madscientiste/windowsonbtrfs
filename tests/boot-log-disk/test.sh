#!/usr/bin/env bash
# Starts our boot loader in a small VM without Windows, on a disk with only a boot partition of 300 MB.
#   missing: the log is made, with nothing secret in it.    many: after many starts, it has the same size.
#   no_log: a read-only log or a full partition changes nothing for the start.
#   cut_later: the power goes after each write of a start. fsck.fat must find no error, and no older start may be lost.
#   cut_first: the same for the start that makes the file. It may only lose free space.
#   failed, good: after a start that failed, the menu says so and offers the older loader. After a good one, it does not.
#   remembered: neither a start that ended in the menu nor a good one of another loader makes it forget the failure.
#   snapshot: a snapshot that failed does not make the menu offer the older loader.
#   secure: with Secure Boot on, the older loader only starts with a good signature.
# Usage: tests/boot-log-disk/test.sh VM [PART]...      (it only takes the boot loader of VM)
# STARTS=70 makes "many" start 70 times (default 4).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
loader="$(loader_of "${1:?usage: test.sh VM [PART]...}")"
shift
[ -f "$loader/quibble.efi" ] || die "no boot loader in $loader: run system/bootloader/build.sh first"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# The firmware settings of any VM with Secure Boot and the lab's own key. The test uses a copy.
SECURE_VARS="${SECURE_VARS:-$LAB/vms/win11-btrfs/vars.fd}"
export SECURE_VARS
python3 "$HERE/test.py" "$loader" "$TMP" "$@"
echo "PASS"
