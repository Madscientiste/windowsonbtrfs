#!/bin/bash
# The Linux of test.sh. The kernel's command line says which case: lab.case=NAME, or lab.case=other for the other system.
cd "$(dirname "$0")" || exit 1
case="$(grep -o 'lab.case=[^ ]*' /proc/cmdline | cut -d= -f2)"
say() { printf "\nSTEP %s\n" "$*" >/dev/ttyS0; }
either() { # either LINE GOOD BAD COMMAND...
    local line="$1" good="$2" bad="$3"
    shift 3
    if "$@" >/dev/null 2>&1; then say "$line $good"; else say "$line $bad"; fi
}
within() { # within SECONDS COMMAND...
    local left=$(($1 * 5))
    shift
    until "$@" >/dev/null 2>&1; do
        [ $((left -= 1)) -gt 0 ] || return 1
        sleep 0.2
    done
}
sums() { (cd "$1" && find "$2" -type f | sort | xargs sha256sum); }

if [[ "$case" = other* ]]; then
    mount LABEL=shared /mnt
    if [ "$case" = other-cut ]; then
        # Saved for sure, but only in the log of btrfs. Then the power goes.
        echo precious >/mnt/other/keep
        sync /mnt/other/keep && say "OTHER-WROTE one file, then lost power"
        sleep 0.5
        echo b >/proc/sysrq-trigger
        sleep 60
    fi
    dd if=/dev/urandom of=/mnt/other/big bs=1M count=100
    for i in {1..50}; do echo "$i" >"/mnt/other/f$i"; done
    sums /mnt other >/tmp/other.sums
    cp /tmp/other.sums /mnt/other/sums
    umount /mnt && say OTHER-WROTE
    systemctl poweroff
    exit
fi

uuid="$(blkid -s UUID -o value /dev/vdc1)"
at=/data
if [ "$case" = refuse ]; then
    exec 2>/dev/ttyS0
    insmod loop.ko.zst
    insmod usb-storage.ko.zst
    truncate -s 300M /tmp/{one,two,three}
    for i in one two three; do losetup -f /tmp/$i; done
    mount /dev/vdc1 /mnt
    mark=/mnt/.shared-with-windows
    within 20 test -b /dev/sda
    refuses() { # refuses NAME DEVICE TEXT
        udevadm settle
        ./shared-drive-setup.sh install "$(blkid -s UUID -o value "$2")" >/tmp/refused 2>&1
        cat /tmp/refused >/dev/ttyS0
        either REFUSES "$1" "not $1" grep "$3" /tmp/refused
    }
    stand_in() { # stand_in PROGRAM LINE
        printf '#!/bin/sh\n%s\n' "$2" >"/usr/local/bin/$1"
        chmod 755 "/usr/local/bin/$1"
    }
    lsblk -o NAME,FSTYPE,HOTPLUG,TRAN >/dev/ttyS0
    mkfs.btrfs -qf /dev/sda
    refuses usb /dev/sda 'USB or removable'
    mkfs.btrfs -qf -d single -m raid1 /dev/loop0 /dev/loop1
    refuses several /dev/loop0 'more than one partition'
    mkfs.btrfs -qf /dev/loop2
    refuses no-partition /dev/loop2 'encryption, LVM or RAID'
    mkdir -p /mnt/@/etc
    touch /mnt/@/etc/os-release
    refuses linux-system /dev/vdc1 'a whole system.*/@/etc/os-release'
    rm -r /mnt/@
    mount -o remount,ro /mnt
    refuses read-only /dev/vdc1 'read-only now'
    mount -o remount,rw /mnt
    # Windows may only write when all of it worked, so a failure must also take the file of an older installation away.
    touch "$mark"
    # shellcheck disable=SC2016
    stand_in systemctl '[ "$1" != enable ] && exec /usr/bin/systemctl "$@"'
    refuses no-unit /dev/vdc1 'did not take the unit'
    either MARK "gone after a failure" "left after a failure" test ! -e "$mark"
    rm /usr/local/bin/systemctl
    hash -r
    # Numbers that are not on the list. In bash, 0 would be the last drive.
    printf '0\n08\n99\n' | ./shared-drive-setup.sh install >/tmp/chosen 2>&1
    cat /tmp/chosen >/dev/ttyS0
    either LIST "takes no wrong number" "took a wrong number" grep 'no drive was chosen' /tmp/chosen
    # By hand, from the list. The disk of this Linux is a btrfs too.
    n="$(lsblk -rno FSTYPE,UUID | awk '$1 == "btrfs" && !seen[$2]++ { print $2 }' | grep -n "$uuid" | cut -d: -f1)"
    echo "$n" | ./shared-drive-setup.sh install >/tmp/chosen 2>&1
    cat /tmp/chosen >/dev/ttyS0
    either LIST "installed the drive" "did not install the drive" grep "$uuid" "$mark"
    refuses second /dev/loop2 'only one drive'
    echo n | ./shared-drive-setup.sh remove
    either MARK "stays without a yes" "gone without a yes" test -e "$mark"
    # The file goes first, so what stops here leaves the protection.
    mount -o remount,ro /mnt
    echo y | ./shared-drive-setup.sh remove
    either PROTECTION "stays with the file" "gone before the file" systemctl is-enabled "shared-drive-sleep@$uuid.service"
    stand_in uname 'echo 7.0.14-arch1-1'
    refuses old-kernel /dev/vdc1 'needs Linux 7.1'
    systemctl poweroff
    exit
fi
[ "$case" != busy-covered ] || at=/srv/data
# How btrfs trims by itself, with its other options, and whether fstrim works.
trims() { echo "$(findmnt -rn -t btrfs -M "$at" -o FS-OPTIONS)" "$(fstrim -v "$at" | grep -c trimmed)"; }
# How much of the disk was trimmed until now.
trimmed() { awk '{ print $14 }' "${1:-/sys/block/vdc/stat}"; }
swapon /dev/vdb
as_ada() { systemd-run -q --user -M ada@ "$@"; }
runs() { pgrep -f "$1" >/dev/null; }
is_rw() { findmnt -rn -t btrfs -M "$at" -o OPTIONS | grep -q '^rw'; }
journal() { journalctl -b -o cat -u 'shared-drive-*' | grep -q "$1"; }
mkdir -p /data /srv/data
case "$case" in
*udisks*)
    at="$(busctl call org.freedesktop.UDisks2 /org/freedesktop/UDisks2/block_devices/vdc1 org.freedesktop.UDisks2.Filesystem \
        Mount 'a{sv}' 1 as-user s ada | cut -d'"' -f2)"
    ;;
*auto*)
    echo "UUID=$uuid /data btrfs noauto,x-systemd.automount 0 0" >>/etc/fstab
    systemctl daemon-reload
    systemctl start data.automount
    ;;
*)
    [ "$case" != busy-same ] || options=,noacl
    echo "UUID=$uuid $at btrfs nofail${options:-} 0 0" >>/etc/fstab
    if [ "$case" = half-closed ]; then
        mkdir /h
        echo '/data/downloads /h none bind,nofail 0 0' >>/etc/fstab
    fi
    systemctl daemon-reload
    mount "$at"
    ;;
esac
mkdir "$at/linux" "$at/other"
chmod 777 "$at/linux" "$at/other"
dd if=/dev/urandom of="$at/linux/big" bs=1M count=50
if [ "$case" = half-closed ]; then
    mkdir /data/downloads
    echo downloads >/data/downloads/name
    mount /h
fi
sync
sums "$at" linux/big >/tmp/linux.sums
may_trim="$(trims)"
trims_as_before() { [ "$(trims)" = "$may_trim" ]; }
echo "trims: $may_trim" >/dev/ttyS0
# The second time is an update.
for _ in 1 2; do ./shared-drive-setup.sh install "$uuid" >/dev/ttyS0 2>&1; done
either MARK written missing grep "$uuid" "$at/.shared-with-windows"
as_ada --unit=bystander sleep 7777
case "$case" in
busy*)
    as_ada --unit=player "$PWD/music-player" "$at"
    [ "$case" != busy-changed ] || as_ada --unit=editor "$PWD/music-player" "$at" stubborn
    # A system service that saves all the time, so also as Linux wakes up.
    [ "$case" != busy-log ] || systemd-run -q --unit=saver bash -c "while echo x && sync $at/linux/saver; do sleep 0.02; done >$at/linux/saver"
    # Here nothing else may keep the drive open.
    [[ "$case" != busy-container && "$case" != busy-outside ]] || systemctl --user -M ada@ stop player
    if [ "$case" = busy-container ]; then
        systemd-run -q --unit=box unshare -m sh -c "mount --bind $at/linux /mnt && umount $at && cd / && exec sleep 6003"
        within 5 grep -q /mnt "/proc/$(systemctl show -P MainPID box)/mounts"
    fi
    [ "$case" != busy-trim ] || systemd-run -q --unit=trimmer bash -c "while sleep 0.1; do fstrim $at; done"
    if [ "$case" = busy-session ]; then
        # btrfs trims the place of this file, in many small steps. That starts 10 seconds later, and takes more than a minute.
        echo 32768 >"/sys/fs/btrfs/$uuid/discard/max_discard_size"
        echo 100 >"/sys/fs/btrfs/$uuid/discard/iops_limit"
        dd if=/dev/urandom of="$at/linux/gone" bs=1M count=300
        sync
        rm "$at/linux/gone"
        sync
        before="$(trimmed)"
        trims_more() { [ "$(trimmed)" -gt $((before + 1000)) ]; }
        within 30 trims_more && say BACKGROUND-TRIMS started
        cp counter /usr/lib/systemd/system-sleep/
    fi
    if [ "$case" = busy-killed ]; then
        # Fills the drive faster than the disk writes, so the freeze is slow. Then "pre" is killed, and "post" can't start.
        systemd-run -q --unit=filler bash -c "while :; do dd if=/dev/urandom of=$at/linux/fill bs=1M count=200 conv=notrunc; done"
        cp killer /usr/lib/systemd/system-sleep/
    fi
    if [ "$case" = busy-image ]; then
        # btrfs, because the kernel of Arch has that one built in.
        insmod loop.ko.zst
        truncate -s 300M "$at/linux/image"
        mkfs.btrfs -q "$at/linux/image"
        mount -o loop "$at/linux/image" /mnt
    fi
    if [ "$case" = busy-network ]; then
        # A file system whose server never answers, and a program that has its folder open.
        mkdir /net
        systemd-run -q --unit=network bash -c 'exec 3<>/dev/fuse
            mount -i -t fuse -o fd=3,rootmode=40000,user_id=0,group_id=0 none /net
            exec perl -e "my \$folder = q(/net); syscall(2, \$folder, 010000000); sleep"'
        sleep 1
    fi
    if [ "$case" = busy-balance ]; then
        systemd-run -q --unit=balance btrfs balance start --full-balance "$at"
        within 5 grep -q '^balance$' "/sys/fs/btrfs/$uuid/exclusive_operation"
    fi
    [ "$case" != busy-hookless ] || chmod -x /usr/lib/systemd/system-sleep/shared-drive-sleep-*
    [ "$case" != busy-missing ] || cp remover /usr/lib/systemd/system-sleep/
    if [ "$case" = busy-outside ]; then
        mkdir "$at/inner"
        mount -t tmpfs none "$at/inner"
        as_ada --unit=inner --working-directory="$at/inner" sleep 6005
        as_ada --unit=private unshare -rm sh -c "mount -t tmpfs none $at && cd $at && exec sleep 6006"
        sleep 1
    fi
    [ "$case" != busy-session ] || as_ada --unit=desktop --slice=session.slice --working-directory="$at/linux" sleep 6001
    within 10 test -s "$at/linux/open.txt"
    [ "$case" != busy-covered ] || mount --bind /srv /srv
    ;;
absent)
    umount /data
    echo 1 >"$(readlink -f /sys/block/vdc/device/..)/remove"
    ;;
esac
# Looks like a Linux that can't cut the drive off.
[ "$case" != busy-unprotected ] || { printf '#!/bin/sh\necho 7.0.14-arch1-1\n' >/usr/local/bin/uname && chmod 755 /usr/local/bin/uname; }
# Not saved yet, so that closing has something to do.
[[ "$case" = absent || "$case" = busy-covered ]] || dd if=/dev/urandom of="$at/linux/late" bs=1M count=50
if [[ "$case" = idle-gap-* ]]; then
    systemd-run -q --unit=looker bash -c "while sleep 0.05; do ls /data/; fstrim /data; done"
    # Another disk has a lot to save, so there is time to open the drive again after "close".
    dd if=/dev/urandom of=/root/dirty bs=1M count=150
fi
if [ "$case" = idle-gap-mount ]; then
    # Opens it for sure, although "close" keeps the partition for itself.
    printf '[Unit]\nDefaultDependencies=no\nAfter=shared-drive-sleep@%s.service\nBefore=systemd-hibernate.service\n[Service]\nType=oneshot\n' "$uuid" >/etc/systemd/system/gap.service
    echo 'ExecStart=bash -c "pkill -f [O]_EXCL; sleep 0.2; mount /data && echo GAP-MOUNT >/dev/ttyS0"' >>/etc/systemd/system/gap.service
    systemctl daemon-reload
    systemctl add-requires systemd-hibernate.service gap.service
fi
over() { [ -z "$(systemctl list-jobs --no-legend)" ]; }
if [ "$case" = busy-notes ]; then
    # Two notes of the script fail. First the one that the drive must be compared: Linux may not hibernate then.
    printf '#!/bin/sh\ncase "$*" in *.compare) exit 1 ;; esac\nexec /usr/bin/touch "$@"\n' >/usr/local/bin/touch
    chmod 755 /usr/local/bin/touch
    systemctl hibernate
    sleep 1
    within 60 over
    within 20 trims_as_before && journal "No hibernation: the drive can't be protected" && say REFUSED without the first note
    rm /usr/local/bin/touch
    # Then, once, the one that the drive changed.
    printf '#!/bin/sh\ncase "$*" in "-c %%i /sys/fs/btrfs/"*) mkdir /tmp/failed 2>/dev/null && exit 1 ;; esac\nexec /usr/bin/stat "$@"\n' >/usr/local/bin/stat
    chmod 755 /usr/local/bin/stat
fi

if [ "$case" = half-closed ]; then
    # A program opens the drive right before "umount /data", once. The folder /h is already closed then.
    printf '#!/bin/sh\n[ "$*" != "-- /data" ] || ! mkdir /tmp/half 2>/dev/null || exit 32\nexec /usr/bin/umount "$@"\n' >/usr/local/bin/umount
    chmod 755 /usr/local/bin/umount
fi

say HIBERNATING
systemctl hibernate
sleep 1
within 60 over
say AWAKE

program_writes() {
    touch /tmp/write
    within 5 test -s /tmp/written
    say PROGRAM-WRITES "$(cat /tmp/written)"
}
waits_for() { within 15 journal "read-only until this lets go of it: $1" || say NOT-IN-JOURNAL "$1"; }
# spares TEXT NAME PATTERN: the journal names TEXT, and neither PATTERN nor the music player ended.
spares() {
    waits_for "$1"
    sleep 1
    runs "$3" && runs music-player && ! is_rw && say SPARED "$2"
}
case "$case" in
idle-auto) ls /data ;;
busy-session)
    spares 'sleep ([0-9]*)\.' "a desktop service" 'sleep 6001'
    sleep 3
    echo "trimmed: $(trimmed /tmp/stat), then $(trimmed)" >/dev/ttyS0
    either BACKGROUND-TRIMS stopped "went on" test "$(trimmed)" = "$(trimmed /tmp/stat)"
    # A terminal session, whose login shell has its working folder on the drive.
    systemd-run -q --unit=terminal -p User=ada -p PAMName=login -p WorkingDirectory="$at/linux" \
        bash -c 'exec -a -bash bash -c "while sleep 1; do : 6002; done"'
    # Listens where programs look for their screen, as a Wayland desktop does.
    as_ada --unit=screen --working-directory="$at/linux" systemd-socket-activate -l /run/user/1000/wayland-0 true
    sleep 2
    cat "/proc/$(pgrep -o -f 'do : 6002')/cgroup" >/dev/ttyS0
    systemctl --user -M ada@ stop desktop
    spares 'bash (.*systemd-socket-' "a login shell and a screen" 'do : 6002'
    program_writes
    systemctl stop terminal
    systemctl --user -M ada@ stop screen
    ;;
busy-outside)
    waits_for 'unshare\|sleep'
    sleep 6
    runs 'sleep 6005' && runs 'sleep 6006' && say SPARED programs that only have the path in common
    systemctl --user -M ada@ stop inner private
    sleep 3
    umount "$at/inner"
    ;;
busy-container)
    waits_for 'sleep ([0-9]*)\.'
    sleep 3
    ls "$at/linux/big" && ! touch "$at/new" && say VISIBLE and read-only
    # These come later, so the script must look again.
    systemd-run -q --unit=rootjob -p WorkingDirectory="$at/linux" sleep 6004
    as_ada --unit=late --working-directory="$at/linux" sleep 6007
    waits_for 'sleep ([0-9]*), sleep ([0-9]*)\.'
    systemctl stop box
    sleep 4
    runs 'sleep 6007' && ! is_rw && systemctl stop rootjob && within 15 is_rw && ! runs 'sleep 6007' && say CLOSED the last program
    ;;
busy-covered)
    umount /srv
    program_writes
    ;;
busy-killed)
    cat /tmp/killed >/dev/ttyS0
    systemctl kill -s KILL filler
    ;;
busy-balance)
    btrfs balance cancel "$at"
    program_writes
    ;;
busy-network)
    within 60 journal 'maybe more programs, because the search stopped' || say NOT-IN-JOURNAL the search
    runs music-player && say SPARED all programs during the search
    systemctl kill -s KILL network
    umount -l /net
    ;;
busy-missing) within 45 journal 'the drive is missing' && say MISSING in the journal ;;
busy-same | busy-unprotected | busy-image)
    sleep 5
    program_writes
    # A normal suspend must not freeze the drive.
    "/usr/lib/systemd/system-sleep/shared-drive-sleep-$uuid" pre suspend
    either SUSPEND "leaves the drive alone" "froze the drive" timeout 5 touch "$at/linux/suspend"
    ;;
absent) echo 1 >/sys/bus/pci/rescan ;;
esac
same() { (cd "$at" && sha256sum --quiet -c "$1"); }
fresh() { is_rw && { [ -e "$at/other/f50" ] || grep precious "$at/other/keep"; }; }
case "$case" in
absent)
    sleep 5
    either DRIVE open closed findmnt -M /data
    ;;
busy-missing) ;;
half-closed | busy-same | busy-unprotected | busy-covered | busy-killed | busy-image | busy-balance) either DRIVE writable read-only is_rw ;;
*)
    either DRIVE writable "$(findmnt -rn -M "$at" -o OPTIONS)" within 40 fresh
    [ "$case" = busy-log ] || either OTHER-FILES right wrong same other/sums
    ;;
esac
if [ "$case" = half-closed ]; then
    [ -d /tmp/half ] && say HALF closed once
    either FOLDER right wrong grep -qx downloads /h/name
fi
# Before the script writes again, because a drive that stayed frozen would stop it here.
journalctl -b -o short-monotonic -u 'shared-drive-*' -u systemd-hibernate --no-pager | sed 's/^/JOURNAL /' >/dev/ttyS0
dmesg | grep -i btrfs | tail -20 | sed "s/^/DMESG /" >/dev/ttyS0
if [[ "$case" != absent && "$case" != busy-missing ]]; then
    # "open" compares the drive first, and that takes a moment on a slow disk.
    either TRIMS "allowed again" "still off" within 20 trims_as_before
    either LINUX-FILES right wrong same /tmp/linux.sums
    either NEW-WRITE ok refused dd if=/dev/urandom of="$at/linux/after" bs=1M count=20 conv=fsync
fi
[ ! -d /tmp/failed ] || say FAILED the second note
[[ "$case" != busy* ]] || either PLAYER runs ended runs music-player
either BYSTANDER runs ended runs 'sleep 7777'
[[ "$case" != *udisks* ]] || either EJECT ok refused runuser -u ada -- udisksctl unmount -b /dev/vdc1
systemctl --failed --no-legend --plain | sed 's/^/STEP FAILED-UNIT /' >/dev/ttyS0
echo y | ./shared-drive-setup.sh remove >/dev/ttyS0 2>&1
left() { find /etc/systemd /usr/local /usr/lib/systemd/system-sleep "$at" -name 'shared-drive-sleep*' -o -name .shared-with-windows | grep .; }
if [ "$case" = busy-missing ]; then
    # Its small file can't be deleted now, so the protection has to stay.
    either REMOVE "waits for the drive" "left the drive alone" systemctl is-enabled "shared-drive-sleep@$uuid.service"
else
    either REMOVE failed clean left
fi
systemctl poweroff
