#!/bin/busybox sh
# The first program of the Linux that Limine starts. Like the laptop's, it lives on one btrfs over two partitions.
/bin/busybox --install -s /bin
export PATH=/bin
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev
for m in xor raid6_pq libcrc32c blake2b_generic xxhash_generic btrfs; do insmod /mod/$m.ko; done
disk=/dev/$(basename "$(dirname "$(grep -l '^lab2 *$' /sys/class/nvme/*/serial)")")n1
mount -t btrfs -o device=${disk}p2,device=${disk}p5 ${disk}p5 /mnt &&
    grep "from Linux" /mnt/last && cat /mnt/photos >/dev/null && echo "a new file" >/mnt/new && umount /mnt &&
    echo LINUX-STARTED
poweroff -f
