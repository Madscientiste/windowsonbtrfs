# shellcheck shell=sh
# Runs in the small Linux while Windows hibernates, or after its last stop. WHAT comes from test.sh.
mount -t btrfs "$WINDOWS" /mnt || exit 1
sum() { head -c 67108864 "/mnt/linux-$1.bin" | md5sum | cut -d' ' -f1; }
case "$WHAT" in
take)
    # Linux renames the page file to a file of its own and fills its first 64 MB. The blocks stay the same ones.
    mv /mnt/pagefile.sys "/mnt/linux-$STEP.bin" || exit 1
    yes "this belongs to Linux" | dd of="/mnt/linux-$STEP.bin" bs=1M count=64 iflag=fullblock conv=notrunc 2>/dev/null || exit 1
    sync
    echo "SUM $(sum "$STEP")"
    ;;
double)
    # Now btrfs keeps two copies of the start of the page file. A dump would only change one of them.
    block=$(btrfs inspect-internal map-swapfile -r /mnt/pagefile.sys) || exit 1
    start=$((block * 4096))
    btrfs balance start -dconvert=dup,devid=1,drange=$start..$((start + 1)) /mnt || exit 1
    ;;
snapshot) btrfs subvolume snapshot /mnt /mnt/linux-snapshot || exit 1 ;;
sum) echo "SUM $(sum "$STEP")" ;;
esac
umount /mnt
