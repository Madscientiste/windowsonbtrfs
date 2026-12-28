# Files on a btrfs of two partitions, then a crash, so that the last file is only in Linux's log.
mount -t btrfs -o device=/dev/vda2,device=/dev/vda3 /dev/vda2 /mnt || exit 1
dd if=/dev/urandom of=/mnt/photos bs=1M count=200 2>/dev/null
sync
echo "from Linux" >/mnt/last
sync /mnt/last || fsync /mnt/last
echo READY
sleep 1 # the line needs time to leave the VM
echo b >/proc/sysrq-trigger
sleep 60
