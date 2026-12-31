# shellcheck shell=sh
# Runs in the small Linux while Windows hibernates: overwrites parts of one file safely, then crashes.
# The first safe write after a mount can be a full save. The later ones only go to the log.
mount -t btrfs "$WINDOWS" /mnt || exit 1
sync
for i in 0 4 8 12 16; do
    head -c 16384 /dev/zero | tr '\0' L | dd of=/mnt/lab/busy-0.bin bs=16384 seek=$i conv=notrunc,fsync 2>/dev/null || exit 1
done
echo SAFE
echo b >/proc/sysrq-trigger
sleep 60
