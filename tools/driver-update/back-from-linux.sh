#!/bin/sh
# Gives Windows its old driver back from Linux, when Windows no longer starts after update.ps1.
# It writes the old driver into the file of the new one, because Linux can't change the registry of Windows.
# Usage: sudo sh back-from-linux.sh FOLDER   (the folder where the C: of Windows is mounted)
stop() { echo "STOPPED: $1" && exit 1; }
[ -n "$1" ] || stop "give the folder where the C: of Windows is mounted."
disk="$(cd "$1" && pwd -P)"
cd "$1/Windows/System32/drivers" || stop "this is not the C: of Windows. Nothing was changed."
[ -f btrfs-update.sha256 ] || stop "this Windows has no driver update to take back. Nothing was changed."
{ read -r sum old && read -r _ new; } <btrfs-update.sha256
# Only plain files of this folder count.
[ "$(pwd -P)" = "${disk%/}/Windows/System32/drivers" ] || stop "the folder of the drivers is a link. Nothing was changed."
case "$old$new" in */*) stop "the note names a file in another folder. Nothing was changed." ;; esac
for file in btrfs-update.sha256 "$old" "$new"; do
    [ ! -L "$file" ] || stop "$file is a link. Nothing was changed."
done
is_old() { [ "$(sha256sum <"$1")" = "$sum  -" ]; }
[ -f "$new" ] || stop "the new driver $new is gone. Nothing was changed."
is_old "$old" || stop "the old driver $old is gone or damaged. Nothing was changed."
# Into the same file, so that it keeps the rights that Windows gave it.
cat <"$old" >"$new" && sync
is_old "$new" || stop "the copy is damaged. Don't start Windows. Run this again."
echo "DONE: Windows uses $old at its next start. Then run update.ps1 -Undo there."
