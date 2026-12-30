# Runs in a real Linux: counts, reads and deletes the names, then tries to go over the limit itself.
mount -t btrfs "$WINDOWS" /mnt || exit 1
d=/mnt/lab
expect() {
    n="$(ls "$d/hash-$1" | wc -l)"
    cat "$d/hash-$1"/* >/dev/null || exit 1
    echo "LINUX $1 $n"
    [ "$n" = "$2" ] || exit 1
}
expect create 58
expect rename 57
expect link 58
expect delete 52
expect cancel 57
rm -r "$d"/hash-delete "$d"/hash-link || exit 1
for f in "$d"/hash-rename/n*; do mv "$f" "$d/one" && mv "$d/one" "$f" || exit 1; done
sync
umount /mnt || exit 1
mount -t btrfs "$WINDOWS" /mnt || exit 1
expect rename 57
umount /mnt
