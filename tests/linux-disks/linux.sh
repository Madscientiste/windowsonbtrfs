# Makes the files of a Linux on its two partitions, with Linux's owners and modes. A big file spreads over both. Then
# Linux crashes, so that the last file is only in its log. /dev/vdb starts with the lab's static btrfs tool.
dd if=/dev/vdb of=/bin/btrfs bs=1M count=8 2>/dev/null && chmod +x /bin/btrfs
mount -t btrfs -o device=/dev/vda1,device=/dev/vda2 /dev/vda1 /mnt || exit 1
btrfs subvolume create /mnt/root /mnt/home >/dev/null || exit 1
r=/mnt/root h=/mnt/home
mkdir -p $r/etc $h/ada/odd $h/shared
echo linux-lab >$r/etc/hostname
echo 'root:$6$secret' >$r/etc/shadow
echo mine >$h/ada/private.txt
echo notes >$h/ada/notes.txt
echo all >$h/shared/public.txt
for name in 'a:b.txt' 'what?.txt' 'star*.txt' 'pipe|.txt' 'lt<gt>.txt' 'quote".txt' 'back\slash.txt' 'dot.' 'space ' \
    CON nul.txt Readme README plain.txt; do
    printf '%s' "$name" >"$h/ada/odd/$name"
done
ln -s /home/ada/notes.txt $h/ada/link-to-notes
chown -R 0:0 $r $h
chmod 600 $r/etc/shadow
chown -R 1000:1000 $h/ada
chmod 700 $h/ada
chmod 600 $h/ada/private.txt
dd if=/dev/urandom of=$h/ada/photos.bin bs=1M count=700 2>/dev/null
echo "PHOTOS $(sha256sum $h/ada/photos.bin | cut -d' ' -f1)"
btrfs device usage /mnt | sed 's/^/USAGE /'
sync
echo "from Linux" >$h/ada/last.txt
sync $h/ada/last.txt || fsync $h/ada/last.txt
echo READY
sleep 1 # the line needs time to leave the VM
echo b >/proc/sysrq-trigger
sleep 60
