# Runs in the small Linux: mounting replays the log.
mount -t btrfs "$WINDOWS" /mnt || exit 1
dmesg | grep -q 'start tree-log replay' && echo LOG-REPLAYED
tar -cf /dev/vdb -C /mnt/lab/safe-write-cut direct.bin flushed.bin small.bin || exit 1
umount /mnt
