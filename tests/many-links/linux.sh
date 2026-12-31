#!/bin/sh
# Runs in a real Linux: counts and reads the links, makes one more, then deletes them.
mount -t btrfs "$WINDOWS" /mnt || exit 1
for want in "one 440" "again-1 440" "again-2 440" "again-3 440" "again-4 440" "again-5 440" "many 602"; do
    d="/mnt/lab/${want% *}" n="${want#* }"
    [ "$(find "$d" -type f | wc -l)" = "$n" ] && [ "$(stat -c %h "$d/original.jpg")" = "$n" ] || exit 1
    [ "$(md5sum "$d"/* | cut -c 1-32 | sort -u)" = "$(printf 'a photo' | md5sum | cut -c 1-32)" ] || exit 1
    ln "$d/original.jpg" "$d/a link that Linux made.jpg" || exit 1
    echo "LINUX ${want% *} $n"
    rm "$d"/*copy* || exit 1
    [ "$(stat -c %h "$d/original.jpg")" = "$(find "$d" -type f | wc -l)" ] || exit 1
done
umount /mnt
