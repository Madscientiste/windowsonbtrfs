# shellcheck shell=busybox
# Runs back-from-linux.sh on the C: of Windows, in the small Linux of tools/lab/linux-vm.sh.
mount -t btrfs "$WINDOWS" /mnt || exit 1
sh /file /mnt
code=$?
umount /mnt
exit $code
