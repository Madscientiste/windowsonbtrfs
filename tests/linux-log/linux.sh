# Runs in the small Linux: overwrites every fourth part, then crashes without unmounting.
mount -t btrfs "$WINDOWS" /mnt || exit 1
i=0
while [ $i -lt 256 ]; do
    head -c 16384 /dev/zero | tr '\0' L | dd of=/mnt/lab/linux.bin bs=16384 seek=$i conv=notrunc,fsync 2>/dev/null || exit 1
    i=$((i + 4))
done
echo SAFE
echo b >/proc/sysrq-trigger
sleep 60
