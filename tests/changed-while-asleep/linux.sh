# Runs in the small Linux while Windows hibernates: writes 200 files, and takes space Windows thinks is free.
mount -t btrfs "$WINDOWS" /mnt || exit 1
mkdir -p /mnt/lab/linux
i=0
while [ $i -lt 200 ]; do
    yes "Linux wrote file $i" | head -c 1000000 >/mnt/lab/linux/$i || exit 1
    i=$((i + 1))
done
umount /mnt
