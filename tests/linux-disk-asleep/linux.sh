# Runs in the small Linux while Windows hibernates: changes files on Linux's own disk, as a normal evening in Linux does.
mount -t btrfs /dev/vda1 /mnt || exit 1
echo "changed by Linux" >/mnt/notes.txt
echo "made by Linux" >/mnt/new.txt
mv /mnt/old-name.txt /mnt/new-name.txt
yes "a new big file" | head -c 60000000 >/mnt/big.bin
umount /mnt
echo CHANGED
