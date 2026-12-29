# Files of a Linux user (number 1000, group 1001), as Linux makes them.
mount -t btrfs "$WINDOWS" /mnt
d=/mnt/lab/linux
mkdir -p $d/private-folder/public $d/shared
echo mine >$d/private.txt
echo all >$d/public.txt
echo group >$d/group.txt
echo inside >$d/private-folder/inside.txt
echo deep >$d/private-folder/public/deep.txt
echo root >$d/root-only.txt
for f in replace rename delete overwrite again; do echo old >$d/shared/$f.txt; done
chown -R 1000:1001 $d
chmod 755 $d $d/shared
chmod 755 $d/private-folder/public
chmod 700 $d/private-folder
chmod 600 $d/private.txt $d/shared/*
chmod 644 $d/public.txt $d/private-folder/inside.txt $d/private-folder/public/deep.txt
chmod 640 $d/group.txt
chmod 4750 $d/shared/again.txt # new content must not get the setuid
chown 0:0 $d/root-only.txt
chmod 600 $d/root-only.txt
echo $(($(stat -c %i $d/private-folder/inside.txt) - $(stat -c %i $d/public.txt))) >$d/steps.txt
umount /mnt
echo "MADE"
