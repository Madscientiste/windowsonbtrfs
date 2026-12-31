#!/usr/bin/env bash
# Closes a btrfs drive that Windows shares before Linux hibernates, and opens it again after waking up.
# docs/features/shared-drive-sleep.md says what the person sees. systemd calls "close", "pre", "post" and "open".
# Usage, as root: shared-drive-sleep.sh install UUID, or shared-drive-sleep.sh remove UUID
set -uo pipefail
uuid="${2:-}"
[[ "${1:-}" =~ ^(install|remove|close|pre|post|open)$ && "$uuid" =~ ^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$ ]] || {
    sed -n '4s/^# //p' "$0" >&2
    exit 2
}
PROGRAM=/usr/local/lib/shared-drive-sleep.sh
UNIT=/etc/systemd/system/shared-drive-sleep@.service
HOOK="/usr/lib/systemd/system-sleep/shared-drive-sleep-$uuid"
OPENER="shared-drive-open-$uuid.service"
DEVICE="/dev/disk/by-uuid/$uuid"
# The kernel has this folder as long as anything holds the drive open, also in another mount namespace.
KERNEL="/sys/fs/btrfs/$uuid"
# The mounts. Beside it: .id (see users), .super (the superblock as Linux went to sleep), .changed (another system wrote).
# Memory keeps these files during hibernation, and a restart removes them.
STATE="/run/shared-drive-sleep/$uuid"
FREEZE=/sys/power/freeze_filesystems

die() {
    echo "error: $*" >&2
    exit 1
}

# Each place that shows the drive: its path, the folder of the drive it shows, and its options.
mounts() {
    [ ! -d "$KERNEL" ] || findmnt -rn -t btrfs -S "/dev/$(ls "$KERNEL/devices")" -o TARGET,FSROOT,OPTIONS
}

# Notes the mounts. An older note is of a drive that did not open again yet, so it stays.
remember() {
    local at id
    [ ! -s "$STATE" ] || return 0
    mkdir -p "${STATE%/*}"
    mounts >"$STATE"
    read -r at _ <"$STATE" || return 0
    id="$(stat -fc %i "$(printf %b "$at")")"
    echo "${id%????????}" >"$STATE.id"
}

# The number of each process that has a file or its working folder on the drive. btrfs gives each file an ID of its file
# system. Only the last 8 digits differ between subvolumes.
users() {
    find /proc/[0-9]*/{cwd,root,exe,fd,map_files} -lname '/*' -exec stat -fLc '%i %n' {} + 2>/dev/null |
        awk -v id="$(cat "$STATE.id")" 'substr($1, 1, length($1) - 8) == id { split($2, part, "/"); print part[3] }' | sort -u
}

# One process of each container that has the drive mounted for itself, so that "umount" here does not reach it.
containers() {
    local pid
    awk -v drive=" - btrfs /dev/$(ls "$KERNEL/devices") " '
        !index($0, drive) { next }
        {
            here = $1 in ours
            for (i = 7; $i != "-"; i++) { sub(/.*:/, "", $i); if (($5, $i) in ours) here = 1 }
            if (FILENAME == "/proc/self/mountinfo") {
                ours[$1]
                for (i = 7; $i != "-"; i++) ours[$5, $i]
            } else if (!here) { split(FILENAME, part, "/"); print part[3]; nextfile }
        }' /proc/self/mountinfo /proc/[0-9]*/mountinfo 2>/dev/null | sort -n | while read -r pid; do
        echo "$(readlink "/proc/$pid/ns/mnt") $pid"
    done | sort -u -k1,1 | cut -d' ' -f2
}

# Fails when the drive is still open. Then it stays visible: a program would save its files in the empty folder.
unmount() {
    local at folder options
    [ -d "$KERNEL" ] || return 0
    [ -z "$(users)$(containers)" ] || return 1
    # The last place first, because one can be inside another.
    mounts | tac | while read -r at _; do umount -- "$(printf %b "$at")"; done
    [ -d "$KERNEL" ] || return 0
    while read -r at folder options <&3; do
        at="$(printf %b "$at")"
        [ ! -e "$STATE.changed" ] || options="${options/#rw,/ro,}"
        findmnt -rn -t btrfs -M "$at" >/dev/null || mount -o "$(printf %b "$options")" -- "$DEVICE" "$at"
    done 3<"$STATE"
    return 1
}

# names PID...: those that still run.
names() {
    local pid name list=
    for pid in "$@"; do
        ! name="$(cat "/proc/$pid/comm" 2>/dev/null)" || list+="${list:+, }$name ($pid)"
    done
    echo "${list:-something that is no program, such as a disk mounted inside it}"
}

# In words of 8 bytes. Word 9 is the number of saves.
superblock() { dd if="/dev/$(ls "$KERNEL/devices")" iflag=direct bs=4096 skip=16 count=1 2>/dev/null | od -An -v -tx8 -w4096; }

# Makes btrfs refuse everything from now on, and write nothing more: BTRFS_IOC_SHUTDOWN, without saving its log.
cut_off() {
    # shellcheck disable=SC2016
    perl -e 'open(my $drive, "<", $ARGV[0]) or die "$!\n"; my $how = pack("L", 2); ioctl($drive, 0x8004587D, $how) or die "$!\n"' "$1"
}

close_drive() {
    local pids
    systemctl stop "$OPENER" 2>/dev/null
    { echo 1 >"$FREEZE"; } 2>/dev/null
    [ -d "$KERNEL" ] || return 0
    remember
    ! unmount || return 0
    mapfile -t pids < <(
        users
        containers
    )
    if [ "$(cat "$FREEZE" 2>/dev/null)" = 1 ]; then
        echo "The drive stays open, because of: $(names "${pids[@]}"). It is frozen during hibernation."
        return 0
    fi
    echo "No hibernation: this Linux can't protect the drive, which is in use by: $(names "${pids[@]}")." >&2
    return 1
}

# Right before the computer sleeps. systemd has stopped the programs of the users, but not its own services. So freeze the
# drive until after_sleep has compared it.
before_sleep() {
    local at
    [ -d "$KERNEL" ] && [ -s "$STATE" ] && [ ! -e "$STATE.changed" ] && [ ! -e "$STATE.super" ] || return 0
    read -r at _ < <(mounts)
    at="$(printf %b "$at")"
    fsfreeze -f "$at" || die "can't freeze the drive. Only the kernel compares it after waking up."
    superblock >"$STATE.super"
}

after_sleep() {
    local at before now
    [ -e "$STATE.super" ] || return 0
    read -r at _ < <(mounts)
    at="$(printf %b "$at")"
    read -ra before <"$STATE.super"
    read -ra now < <(superblock)
    if [ "${before[*]}" != "${now[*]}" ]; then
        # The kernel makes the drive read-only when the number of saves is another one. A Linux that lost power can leave
        # files in the log only, with the same number.
        if [ ${#now[@]} = 0 ] || [ "${before[9]:-}" = "${now[9]}" ]; then
            cut_off "$at" || die "the drive changed, and this Linux can't let go of it. It stays frozen until a restart."
        fi
        stat -c %i "$KERNEL" >"$STATE.changed"
    fi
    rm -f "$STATE.super"
    fsfreeze -u "$at"
}

# The processes that a desktop or a terminal session needs: the leader of each session and its first child, the
# programs that draw the windows, and the parents of all these.
session_processes() {
    local pid session socket
    {
        for session in $(loginctl list-sessions --no-legend | awk '{ print $1 }'); do
            pid="$(loginctl show-session -P Leader "$session")"
            echo "$pid"
            # The user manager starts every program, so its children don't count.
            [ "$(cat "/proc/$pid/comm" 2>/dev/null)" = systemd ] || pgrep -P "$pid"
        done
        awk '$8 ~ /\/(wayland-|\.X11-unix\/X)[0-9]+$/ { print $7 }' /proc/net/unix | while read -r socket; do
            find /proc/[0-9]*/fd -lname "socket:\[$socket\]" 2>/dev/null
        done | cut -d/ -f3
        pgrep -x xinit | xargs -r -n 1 pgrep -P
    } | while read -r pid; do
        while [ "${pid:-1}" -gt 1 ]; do
            echo "$pid"
            pid="$(awk '$1 == "PPid:" { print $2 }' "/proc/$pid/status" 2>/dev/null)"
        done
    done
}

# must_live PID SESSION-PROCESSES: whether more than one program could end with it. systemd keeps normal programs in
# app.slice and background.slice, and everything that a desktop needs somewhere else.
must_live() {
    local group first=""
    # It ended by itself meanwhile.
    group="$(cat "/proc/$1/cgroup" 2>/dev/null)" || return 1
    ! grep -qx "$1" <<<"$2" || return 0
    case "$group" in
    */user@*.service/app.slice/* | */user@*.service/background.slice/*) return 1 ;;
    # A login shell has a dash in front of its name.
    */user.slice/*/session-*.scope*)
        read -r -d '' first 2>/dev/null <"/proc/$1/cmdline"
        [[ "$first" = -* ]]
        ;;
    *) return 0 ;;
    esac
}

# Ends the programs that use the drive. When something else keeps it open, all of them stay.
end_programs() {
    local pid pids session stay text
    mapfile -t pids < <(users)
    mapfile -t stay < <(containers)
    session="$(session_processes)"
    for pid in "${pids[@]}"; do
        ! must_live "$pid" "$session" || stay+=("$pid")
    done
    if [ ${#pids[@]} = 0 ] || [ ${#stay[@]} != 0 ]; then
        text="The drive changed. It stays read-only until this lets go of it: $(names "${stay[@]}")."
        # Without the numbers, because a script can start the same program again and again.
        [ "${text//[0-9]/}" = "$said" ] || echo "$text"
        said="${text//[0-9]/}"
        return
    fi
    echo "The drive changed, so the programs that used it are closed: $(names "${pids[@]}")."
    kill "${pids[@]}" 2>/dev/null
    for _ in {1..25}; do
        sleep 0.2
        # Only those of the first list: a program that came later was not checked.
        mapfile -t pids < <(users | grep -xF "$(printf '%s\n' "${pids[@]}")")
        [ ${#pids[@]} != 0 ] || return
    done
    echo "By force, because they did not end: $(names "${pids[@]}")."
    kill -9 "${pids[@]}" 2>/dev/null
}

# mount_again PATH FOLDER OPTIONS
mount_again() {
    local device
    ! findmnt -rn -t btrfs -M "$1" >/dev/null || return 0
    if findmnt -sn -M "$1" >/dev/null; then
        mount -- "$1"
    elif [[ "$1" =~ ^(/run)?/media/([^/]+)/ ]]; then
        # Through udisks, so that this user can still eject it.
        device="$(basename "$(readlink -f "$DEVICE")")"
        busctl call -q org.freedesktop.UDisks2 "/org/freedesktop/UDisks2/block_devices/${device//-/_2d}" \
            org.freedesktop.UDisks2.Filesystem Mount 'a{sv}' 2 as-user s "${BASH_REMATCH[2]}" options s "${3%%,*}"
    elif [[ "$3" == *"subvol=$2" ]]; then
        mount -o "$3" -- "$DEVICE" "$1"
    fi
    findmnt -rn -t btrfs -M "$1" >/dev/null
}

open_drive() {
    local at folder options failed="" said=""
    [ -s "$STATE" ] || return 0
    [ ! -e "$STATE.super" ] || die "the drive is still frozen. Restart Linux to open it."
    # A USB drive can take a moment to come back.
    for _ in {1..30}; do
        [ ! -b "$DEVICE" ] || break
        sleep 1
    done
    if [ -e "$STATE.changed" ]; then
        [ -b "$DEVICE" ] || die "the drive is gone, so no program was closed."
        # Another number means that somebody already opened it again by hand.
        while [ "$(stat -c %i "$KERNEL" 2>/dev/null)" = "$(cat "$STATE.changed")" ] && ! unmount 2>/dev/null; do
            end_programs
            sleep 2
        done
    fi
    while read -r at folder options <&3; do
        at="$(printf %b "$at")"
        mount_again "$at" "$(printf %b "$folder")" "$(printf %b "$options")" || failed+=" $at"
    done 3<"$STATE"
    rm -f "$STATE" "$STATE".*
    [ -z "$failed" ] || die "the drive did not open again at$failed"
    echo "The drive is open."
}

install_unit() {
    local udisks
    [ -e "$FREEZE" ] || die "this needs Linux 6.16 or later"
    [ "$(lsblk -dno FSTYPE "$DEVICE" 2>/dev/null)" = btrfs ] || die "no btrfs has the UUID $uuid"
    ! grep -q '^/ ' < <(mounts) || die "this is the drive of the running Linux"
    command -v perl >/dev/null || die "this needs perl"
    udisks="$(busctl get-property org.freedesktop.UDisks2 /org/freedesktop/UDisks2/Manager org.freedesktop.UDisks2.Manager \
        Version 2>/dev/null | tr -dc 0-9.)"
    [ -z "$udisks" ] || printf '%s\n' 2.11 "$udisks" | sort -VC ||
        echo "warning: udisks $udisks is older than 2.11. After hibernation, a user can't eject a drive that it opened."
    install -D -m 755 "$0" "$PROGRAM"
    cat >"$HOOK" <<H || die "can't write $HOOK"
#!/bin/sh
exec $PROGRAM "\$1" $uuid
H
    chmod 755 "$HOOK"
    cat >"$UNIT" <<U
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
    systemctl daemon-reload
    systemctl enable -q "shared-drive-sleep@$uuid.service" || die "systemd did not take the unit"
    echo "Linux now closes the drive $uuid before it hibernates."
}

remove_unit() {
    systemctl disable -q "shared-drive-sleep@$uuid.service"
    rm -f "$HOOK"
    # Another drive can still use them.
    compgen -G '/etc/systemd/system/*.requires/shared-drive-sleep@*' >/dev/null || rm -f "$UNIT" "$PROGRAM"
    systemctl daemon-reload
    echo "Linux no longer closes the drive $uuid before it hibernates."
}

case "$1" in
install) install_unit ;;
remove) remove_unit ;;
close) close_drive ;;
pre) before_sleep ;;
post) after_sleep ;;
open) open_drive ;;
esac
