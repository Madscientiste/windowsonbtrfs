#!/usr/bin/env bash
# Sets up the Linux half of a drive that Windows and Linux both write. docs/features/shared-drive.md says how to use it.
# Usage, as root: shared-drive-setup.sh install [UUID], or shared-drive-setup.sh remove
set -uo pipefail
PROGRAM=/usr/local/lib/shared-drive-sleep.sh
UNIT=/etc/systemd/system/shared-drive-sleep@.service
HOOKS=/usr/lib/systemd/system-sleep/shared-drive-sleep-
SCRIPT="$(dirname "$(readlink -f "$0")")/shared-drive-sleep.sh"
# WoB Manager lets Windows write only while this file is at the top of the drive. So it must never be there without the
# protection: "install" makes it last, and "remove" deletes it first. The UUID in it tells a copied file from a real one.
MARK=.shared-with-windows

die() {
    echo "error: $*" >&2
    exit 1
}

# Says which drive, in "uuid".
choose() {
    local id name ids=() lines=() COLUMNS=1
    mapfile -t ids < <(lsblk -rno FSTYPE,UUID | awk '$1 == "btrfs" && !seen[$2]++ { print $2 }')
    [ ${#ids[@]} != 0 ] || die "this computer has no btrfs drive"
    for id in "${ids[@]}"; do
        name="$(lsblk -dno LABEL "/dev/disk/by-uuid/$id")"
        lines+=("${name:-(no name)} $(lsblk -dno SIZE,MOUNTPOINT "/dev/disk/by-uuid/$id")")
    done
    echo "Which drive do you share with Windows?"
    PS3="Number: "
    select _ in "${lines[@]}"; do
        [[ "$REPLY" =~ ^[1-9][0-9]*$ ]] && uuid="${ids[REPLY - 1]:-}" && [ -n "$uuid" ] && return
    done
    die "no drive was chosen"
}

# Shows the drive in the folder "top" as Windows shows it, until this script ends. It never forces anything.
open_top() {
    ! compgen -G "/run/shared-drive-sleep/$uuid*" >/dev/null ||
        die "the drive is still busy with the last hibernation. Try again later, or restart Linux"
    ! grep -q '^ro' < <(findmnt -rno FS-OPTIONS -S "$(readlink -f "$DEVICE")") ||
        die "the drive is read-only now. Open it for writing first"
    top="$(mktemp -d)"
    trap 'umount "$top" 2>/dev/null; rmdir "$top"' EXIT
    mount -t btrfs -o nosuid,nodev,noexec "$DEVICE" "$top" || die "Linux can't open the drive for writing"
}

# Windows must never write to the system of a Linux. It can be deep in subvolumes, such as @/.snapshots/1/snapshot.
systems() {
    [ ! -e "$top/Windows/System32" ] || echo Windows
    find "$top" -maxdepth 4 -type d -print0 | while IFS= read -r -d '' folder; do
        for sign in etc/os-release usr/lib/os-release etc/fstab ostree/repo; do
            [ ! -e "$folder/$sign" ] || echo "${folder#"$top"}/$sign"
        done
    done
}

check_drive() {
    local other found udisks
    [ "$(lsblk -dno FSTYPE "$DEVICE" 2>/dev/null)" = btrfs ] || die "no btrfs has the UUID $uuid"
    # With the disk below it.
    ! grep -q 'usb\|1' < <(lsblk -sno TRAN,HOTPLUG "$DEVICE") ||
        die "this is a USB or removable drive. Only an internal drive works"
    # The superblock says on how many partitions this btrfs is.
    [ "$(od -An -tu8 -j $((65536 + 136)) -N 8 "$DEVICE" | tr -d ' ')" = 1 ] || die "this btrfs has more than one partition"
    other="$(compgen -G "$HOOKS*" | grep -v "$uuid")"
    [ -z "$other" ] || die "only one drive works, and ${other#"$HOOKS"} is set up already. Run \"remove\" first"
    [ "$(lsblk -dno TYPE "$DEVICE")" = part ] || die "Windows can't read a drive with encryption, LVM or RAID"
    open_top
    found="$(systems)"
    [ -z "$found" ] || die "this drive holds a whole system, so Windows must not write to it: ${found%%$'\n'*}"
    udisks="$(busctl get-property org.freedesktop.UDisks2 /org/freedesktop/UDisks2/Manager org.freedesktop.UDisks2.Manager \
        Version 2>/dev/null | tr -dc 0-9.)"
    [ -z "$udisks" ] || printf '%s\n' 2.11 "$udisks" | sort -VC ||
        echo "warning: udisks $udisks is older than 2.11. After hibernation, a user can't eject a drive that it opened."
}

install_protection() {
    install -D -m 755 "$SCRIPT" "$PROGRAM" || die "can't write $PROGRAM"
    cat >"$HOOKS$uuid" <<H || die "can't write $HOOKS$uuid"
#!/bin/sh
# Windows can't start during a normal suspend.
case "\${SYSTEMD_SLEEP_ACTION:-\$2}" in suspend | suspend-after-failed-hibernate) exit ;; esac
exec $PROGRAM "\$1" $uuid
H
    chmod 755 "$HOOKS$uuid" || die "can't write $HOOKS$uuid"
    cat >"$UNIT" <<U || die "can't write $UNIT"
[Unit]
Description=Close the shared drive %i while Linux hibernates
DefaultDependencies=no
StopWhenUnneeded=yes
Before=systemd-hibernate.service systemd-hybrid-sleep.service systemd-suspend-then-hibernate.service

[Service]
Type=oneshot
RemainAfterExit=yes
# When it hangs, the computer does not hibernate, and the drive opens again.
TimeoutStartSec=2min
ExecStart=$PROGRAM close %i
# In a unit of its own, because it can wait for hours, and the next hibernation must not.
ExecStopPost=systemd-run --collect --unit=shared-drive-open-%i $PROGRAM open %i

[Install]
RequiredBy=systemd-hibernate.service systemd-hybrid-sleep.service systemd-suspend-then-hibernate.service
U
    { systemctl daemon-reload && systemctl enable -q "shared-drive-sleep@$uuid.service"; } || die "systemd did not take the unit"
    grep -q "shared-drive-sleep@$uuid.service" < <(systemctl show -P Requires systemd-hibernate.service) ||
        die "systemd would hibernate without the unit"
}

[ "${1:-}" = install ] && [ $# -le 2 ] || [ "$*" = remove ] || {
    sed -n '3s/^# //p' "$0" >&2
    exit 2
}
[ "$(id -u)" = 0 ] || die "run this with sudo"

if [ "$1" = install ]; then
    echo "This needs systemd and Linux 7.1 or later. It takes one internal drive, with a btrfs on one partition."
    echo "It doesn't support a USB drive, encryption, LVM or RAID."
    printf '%s\n' 7.1 "$(uname -r)" | sort -VC || die "this needs Linux 7.1 or later"
    [ -d /run/systemd/system ] || die "this needs systemd"
    command -v perl >/dev/null || die "this needs perl"
    [ -f "$SCRIPT" ] || die "shared-drive-sleep.sh has to be in the same folder"
    uuid="${2:-}"
    [ -n "$uuid" ] || choose
    DEVICE="/dev/disk/by-uuid/$uuid"
    check_drive
    # An older one stays there only when all of this works.
    { rm -f "$top/$MARK" && sync -f "$top"; } || die "can't write to the drive"
    install_protection
    # A power cut must not leave the file without the protection.
    sync
    note="Linux closes the drive $uuid before it hibernates. WoB Manager looks for this file before Windows may write."
    { echo "$note" >"$top/$MARK" && sync -f "$top/$MARK"; } || die "can't write to the drive"
    echo "Done. Linux now closes this drive before it hibernates."
    echo "Next, let Windows write to it: https://github.com/Madscientiste/windowsonbtrfs/blob/main/docs/features/shared-drive.md"
else
    hook="$(compgen -G "$HOOKS*")" || die "no drive is set up"
    uuid="${hook#"$HOOKS"}"
    DEVICE="/dev/disk/by-uuid/$uuid"
    read -rp "First stop Windows from writing to this drive. Is that done? [y/N] " answer
    [[ "$answer" = [yY]* ]] || die "nothing was changed"
    [ -b "$DEVICE" ] || die "the drive $uuid is not there. If it is gone for good, delete $PROGRAM, $UNIT and $hook"
    open_top
    { rm -f "$top/$MARK" && sync -f "$top"; } || die "can't write to the drive"
    systemctl disable -q "shared-drive-sleep@$uuid.service"
    rm -f "$hook" "$UNIT" "$PROGRAM"
    systemctl daemon-reload
    echo "Done. Linux no longer closes this drive before it hibernates."
fi
