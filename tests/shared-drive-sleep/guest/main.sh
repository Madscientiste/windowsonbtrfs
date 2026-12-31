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
swapon /dev/vdb
as_ada() { systemd-run -q --user -M ada@ "$@"; }
runs() { pgrep -f "$1" >/dev/null; }
is_rw() { findmnt -rn -t btrfs -M "$at" -o OPTIONS | grep -q '^rw'; }
journal() { journalctl -b -o cat -u 'shared-drive-*' | grep -q "$1"; }
mkdir -p /data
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
    echo "UUID=$uuid /data btrfs nofail 0 0" >>/etc/fstab
    systemctl daemon-reload
    mount /data
    ;;
esac
mkdir "$at/linux" "$at/other"
chmod 777 "$at/linux" "$at/other"
dd if=/dev/urandom of="$at/linux/big" bs=1M count=50
sync
sums "$at" linux/big >/tmp/linux.sums
./shared-drive-sleep.sh install "$uuid" >/dev/ttyS0 2>&1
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
    if [ "$case" = busy-outside ]; then
        mkdir "$at/inner"
        mount -t tmpfs none "$at/inner"
        as_ada --unit=inner --working-directory="$at/inner" sleep 6005
        as_ada --unit=private unshare -rm sh -c "mount -t tmpfs none $at && cd $at && exec sleep 6006"
        sleep 1
    fi
    [ "$case" != busy-session ] || as_ada --unit=desktop --slice=session.slice --working-directory="$at/linux" sleep 6001
    within 10 test -s "$at/linux/open.txt"
    ;;
absent)
    umount /data
    echo 1 >"$(readlink -f /sys/block/vdc/device/..)/remove"
    ;;
esac
# Looks like Linux before 6.16.
[ "$case" != busy-unprotected ] || mount --bind /dev/null /sys/power/freeze_filesystems
# Not saved yet, so that closing has something to do.
[ "$case" = absent ] || dd if=/dev/urandom of="$at/linux/late" bs=1M count=50

say HIBERNATING
systemctl hibernate
over() { [ -z "$(systemctl list-jobs --no-legend)" ]; }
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
busy-same | busy-unprotected)
    sleep 5
    program_writes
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
busy-same | busy-unprotected) either DRIVE writable read-only is_rw ;;
*)
    either DRIVE writable "$(findmnt -rn -M "$at" -o OPTIONS)" within 20 fresh
    [ "$case" = busy-log ] || either OTHER-FILES right wrong same other/sums
    ;;
esac
# Before the script writes again, because a drive that stayed frozen would stop it here.
journalctl -b -o short-monotonic -u 'shared-drive-*' -u systemd-hibernate --no-pager | sed 's/^/JOURNAL /' >/dev/ttyS0
dmesg | grep -i btrfs | tail -20 | sed "s/^/DMESG /" >/dev/ttyS0
if [ "$case" != absent ]; then
    either LINUX-FILES right wrong same /tmp/linux.sums
    either NEW-WRITE ok refused dd if=/dev/urandom of="$at/linux/after" bs=1M count=20 conv=fsync
fi
[[ "$case" != busy* ]] || either PLAYER runs ended runs music-player
either BYSTANDER runs ended runs 'sleep 7777'
[[ "$case" != *udisks* ]] || either EJECT ok refused runuser -u ada -- udisksctl unmount -b /dev/vdc1
systemctl --failed --no-legend --plain | sed 's/^/STEP FAILED-UNIT /' >/dev/ttyS0
./shared-drive-sleep.sh remove "$uuid"
left() { find /etc/systemd /usr/local /usr/lib/systemd/system-sleep -name 'shared-drive-sleep*' | grep .; }
either REMOVE failed clean left
systemctl poweroff
