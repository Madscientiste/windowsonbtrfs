# Runs in the small Linux: flips one bit of a boot driver, inside its code.
mount -t btrfs "$WINDOWS" /mnt || exit 1
file="$(find /mnt/Windows/System32/drivers -iname disk.sys)"
[ -f "$file" ] || exit 1
old="$(dd if="$file" bs=1 skip=8192 count=1 2>/dev/null | od -An -tu1 | tr -d ' ')"
new=$((old ^ 1))
printf "\\$(printf %03o "$new")" | dd of="$file" bs=1 seek=8192 conv=notrunc,fsync 2>/dev/null || exit 1
echo "CHANGED byte 8192 of $file from $old to $new"
