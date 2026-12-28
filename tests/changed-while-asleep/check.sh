# Runs in the small Linux at the end: every file that Linux wrote must still be whole.
mount -t btrfs -o ro "$WINDOWS" /mnt || exit 1
i=0
bad=0
while [ $i -lt 200 ]; do
    yes "Linux wrote file $i" | head -c 1000000 | cmp -s - /mnt/lab/linux/$i || bad=$((bad + 1))
    i=$((i + 1))
done
echo "FILES 200, $bad bad"
[ $bad = 0 ]
