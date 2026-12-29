echo "STARTS AT $(cat "/sys/class/block/$(basename "$(readlink -f "$WINDOWS")")/start")"
mount -t btrfs "$WINDOWS" /mnt
md5sum /mnt/lab/saved-*/*.bin
umount /mnt
