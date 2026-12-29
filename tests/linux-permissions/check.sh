# What Linux finds after Windows used the files.
mount -t btrfs "$WINDOWS" /mnt
cd /mnt/lab/linux
for f in private.txt private-folder/inside.txt shared/*; do
    echo "LINUX $(stat -c '%n %u:%g %a' "$f") $(head -c 20 "$f")"
done
cd /
umount /mnt
