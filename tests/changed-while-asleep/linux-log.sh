# shellcheck shell=sh
# Runs in the small Linux while Windows hibernates: overwrites a part of one file safely, then crashes.
mount -t btrfs "$WINDOWS" /mnt || exit 1
head -c 16384 /dev/zero | tr '\0' L | dd of=/mnt/lab/busy-0.bin bs=16384 conv=notrunc,fsync 2>/dev/null || exit 1
echo SAFE
echo b >/proc/sysrq-trigger
sleep 60
