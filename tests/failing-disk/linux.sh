mount -t btrfs "$WINDOWS" /mnt
md5sum /mnt/lab/saved-*/*.bin
umount /mnt
