# Linux replays its own log: the last file must be there, and the big file whole.
mount -t btrfs -o device=/dev/vda1,device=/dev/vda2 /dev/vda1 /mnt || exit 1
echo "LAST $(cat /mnt/home/ada/last.txt)"
echo "PHOTOS $(sha256sum /mnt/home/ada/photos.bin | cut -d' ' -f1)"
echo "OWNER $(stat -c '%u:%g %a' /mnt/home/ada/private.txt)"
umount /mnt
