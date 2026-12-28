# Runs in the small Linux: says which number each file of the first Windows holds.
mount -t btrfs -o ro "$WINDOWS" /mnt || exit 1
echo "STATE $(cat /mnt/lab/state.txt)"
for i in $(seq 0 19); do
    n=$(head -c 8 /mnt/lab/safe/$i)
    if yes "$n" | head -n 512 | tr -d '\n' | cmp -s - /mnt/lab/safe/$i; then echo "FILE $i $n"; else echo "FILE $i broken"; fi
done
umount /mnt
