# One turn of Linux on the shared drive, in the small Linux. test.sh puts ROUND=seed, asleep or last first.
DEV=/dev/vda1
M=/mnt
fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
mkdir -p /etc
printf 'root:x:0:0::/:/bin/sh\nada:x:1000:1000::/:/bin/sh\n' >/etc/passwd
printf 'root:x:0:\nada:x:1000:\n' >/etc/group
as_user() { su -s /bin/sh ada -c "$1"; }
fsck() { btrfs check --readonly --check-data-csum $DEV >/tmp/check 2>&1 && echo "CHECK clean $1" || { cat /tmp/check; fail "btrfs check $1"; }; }
# Every file but the folders of the test itself, with its hash. Symbolic links are left out on both sides.
listing() {
    (cd $M && find . \( -path ./check -o -path ./churn -o -path ./sleep -o -path './System Volume Information' -o -path './$RECYCLE.BIN' \) -prune \
        -o -type f -print | sed 's|^\./||' |
        while IFS= read -r f; do echo "$(sha256sum <"$f" | cut -d' ' -f1)  $f"; done) | sort
}
verify() {
    listing >/tmp/actual
    sort $M/check/expected.sha256 | diff - /tmp/actual >/tmp/diff && echo "VERIFY same $(wc -l </tmp/actual) files" ||
        { head -n 20 /tmp/diff; fail "the files differ from what $1 left"; }
}
# owner PATH [MODE]: the file belongs to uid 1000, with MODE or at least the right to write for its owner.
owner() {
    got="$(stat -c '%u %a' "$M/$1")"
    case "$got" in "1000 "${2:-[67]??}) echo "OWNER $1 $got" ;; *) fail "owner and mode of $1 are $got" ;; esac
}

finish() {
    listing >$M/check/expected.sha256
    chown 1000:1000 $M/check/expected.sha256
    btrfs scrub start -B $M >/tmp/scrub 2>&1 && grep -q 'no errors found' /tmp/scrub && echo "SCRUB clean" || { cat /tmp/scrub; fail scrub; }
    umount $M
    fsck "after Linux"
}

case "$ROUND" in
seed)
    # A file made while the mount says nodatacow keeps that for life.
    mount -o nodatacow $DEV $M || exit 1
    mkdir -p $M/work/linux $M/music $M/check
    # As tools/shared-drive-setup.sh leaves it.
    echo "Linux closes the drive $(btrfs filesystem show $DEV | sed -n 's/.*uuid: //p') before it hibernates." >$M/.shared-with-windows
    dd if=/dev/urandom of=$M/work/linux/nocow.bin bs=1M count=8 2>/dev/null
    umount $M
    mount $DEV $M || exit 1
    btrfs property set $M/music compression zstd
    yes 'a song that compresses well' | head -c 20000000 >$M/music/song.txt
    dd if=/dev/urandom of=$M/music/noise.bin bs=1M count=64 2>/dev/null
    cd $M/work/linux
    echo "notes from Linux" >notes.txt
    echo "rename me" >rename-me.txt
    echo "delete me" >delete-me.txt
    dd if=/dev/urandom of=4k.bin bs=4096 count=1 2>/dev/null
    ln 4k.bin 4k-hard.bin
    ln -s ../../music/song.txt link-to-song
    truncate -s 100M sparse.bin
    dd if=/dev/urandom of=sparse.bin bs=4096 count=1 seek=2560 conv=notrunc 2>/dev/null
    echo long >"$(printf 'b%.0s' $(seq 230))"
    cd /
    btrfs subvolume create $M/sub >/dev/null
    echo "inside a subvolume" >$M/sub/inside.txt
    chown -hR 1000:1000 $M/work $M/music $M/sub $M/check
    chmod -R u+rwX,go+rX,go-w $M/work $M/music $M/sub
    btrfs subvolume snapshot -r $M/sub $M/snap-ro >/dev/null
    finish
    ;;
asleep)
    fsck "after Windows went to sleep"
    mount $DEV $M || exit 1
    verify "Windows before sleep"
    [ "$(cat $M/sleep/before.txt 2>/dev/null)" = "written just before sleep" ] && echo "BEFORE-SLEEP on the disk" ||
        fail "what Windows wrote just before sleep is not on the disk"
    owner work/win/notes.txt
    owner work/win/big.bin
    owner work/linux/notes.txt 644
    as_user "echo 'Linux was here' >>$M/work/win/notes.txt" && echo "EDIT Linux changed a Windows file" ||
        fail "uid 1000 can't change a file of Windows"
    # Windows' last writes were in what churn held: Linux takes that space for its own data.
    rm -rf $M/churn
    sync
    mkdir $M/linux-new
    dd if=/dev/urandom of=$M/linux-new/big.bin bs=1M count=600 2>/dev/null
    echo "made by Linux while Windows slept" >$M/linux-new/small.txt
    chown -R 1000:1000 $M/linux-new
    chmod 644 $M/linux-new/*
    finish
    ;;
last)
    fsck "after Windows"
    mount $DEV $M || exit 1
    verify "Windows after it woke up"
    owner linux-new/small.txt 644
    owner work/win/after-sleep.txt
    finish
    ;;
esac
echo "LINUX-DONE $ROUND"
[ "$fails" = 0 ]
