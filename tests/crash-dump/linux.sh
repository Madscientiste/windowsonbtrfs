# shellcheck shell=sh
# Runs in the small Linux while Windows hibernates, or after its last stop. WHAT comes from test.sh.
mount -t btrfs "$WINDOWS" /mnt || exit 1
FILE="/mnt/linux-$STEP/pagefile.sys"
sum() { echo "SUM $(head -c 67108864 "$FILE" | md5sum | cut -d' ' -f1)"; }
case "$WHAT" in
take)
    # Linux moves the page file to a folder of its own and fills its first 64 MB. The blocks stay the same ones.
    mkdir "/mnt/linux-$STEP" && mv /mnt/pagefile.sys "$FILE" || exit 1
    yes "this belongs to Linux" | dd of="$FILE" bs=1M count=64 iflag=fullblock conv=notrunc 2>/dev/null || exit 1
    sync
    sum
    ;;
snapshot)
    btrfs subvolume snapshot /mnt "/mnt/linux-$STEP" || exit 1
    sum
    ;;
sum) sum ;;
esac
umount /mnt
