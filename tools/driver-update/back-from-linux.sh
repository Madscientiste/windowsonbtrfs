#!/bin/sh
# Gives Windows its old driver back from Linux, when Windows no longer starts after update.ps1.
# It writes the old driver into the file of the new one, because Linux can't change the registry of Windows.
# Usage: sudo sh back-from-linux.sh FOLDER   (the folder where the C: of Windows is mounted)
stop() { echo "STOPPED: $1" && exit 1; }
[ -n "$1" ] || stop "give the folder where the C: of Windows is mounted."
cd "$1/Windows/System32/drivers" || stop "this is not the C: of Windows. Nothing was changed."
[ -f btrfs-update.sha256 ] || stop "this Windows has no driver update to take back. Nothing was changed."
{ read -r sum old && read -r _ new; } <btrfs-update.sha256
is_old() { [ "$(sha256sum <"$1")" = "$sum  -" ]; }
[ -f "$new" ] || stop "the new driver $new is gone. Nothing was changed."
is_old "$old" || stop "the old driver $old is gone or damaged. Nothing was changed."
# Into the same file, so that it keeps the rights that Windows gave it.
cat "$old" >"$new" && sync
is_old "$new" || stop "the copy is damaged. Don't start Windows. Run this again."
echo "DONE: Windows uses $old at its next start. Then run update.ps1 -Undo there."
