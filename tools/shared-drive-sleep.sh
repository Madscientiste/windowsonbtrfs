#!/usr/bin/env bash
# Closes a btrfs drive that Windows shares before Linux hibernates, and opens it again after waking up.
# docs/shared-drive-sleep.md says what the person sees. systemd calls "close" and "open".
# Usage, as root: shared-drive-sleep.sh install UUID, or shared-drive-sleep.sh remove UUID
set -uo pipefail
uuid="${2:-}"
[[ "${1:-}" =~ ^(install|remove|close|open)$ && "$uuid" =~ ^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$ ]] || {
    sed -n '4s/^# //p' "$0" >&2
    exit 2
}
PROGRAM=/usr/local/lib/shared-drive-sleep.sh
UNIT=/etc/systemd/system/shared-drive-sleep@.service
OPENER="shared-drive-open-$uuid.service"
DEVICE="/dev/disk/by-uuid/$uuid"
# The kernel has this folder as long as anything holds the drive open, also in another mount namespace.
KERNEL="/sys/fs/btrfs/$uuid"
# Memory keeps this file during hibernation, and a restart removes it.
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
    mkdir -p "${STATE%/*}"
    [ -s "$STATE" ] || mounts >"$STATE"
}

# The last place first, because one can be inside another.
unmount() {
    local at
    mounts | tac | while read -r at _; do umount -- "$(printf %b "$at")"; done
}

# The number of each process that has a file or its working folder on the drive.
holders() {
    local at
    mounts | while read -r at _; do
        at="$(printf %b "$at")"
        find /proc/[0-9]*/{cwd,root,exe,fd,map_files} \( -lname "$at" -o -lname "$at/*" \) 2>/dev/null
    done | cut -d/ -f3 | sort -u
}

# names PID...: those that still run.
names() {
    local pid name list=
    for pid in "$@"; do
        ! name="$(cat "/proc/$pid/comm" 2>/dev/null)" || list+="${list:+, }$name ($pid)"
    done
    echo "${list:-something that this script can not see}"
}

# Each save raises the number in the superblock. A higher one on the disk comes from another system.
changed() {
    local disk memory
    disk="$(dd if="$DEVICE" iflag=direct bs=4096 skip=16 count=1 2>/dev/null | od -An -tu8 -j72 -N8 | tr -d ' ')"
    memory="$(cat "$KERNEL/generation" 2>/dev/null)"
    [ -n "$disk" ] && [ -n "$memory" ] || die "can't read the drive, so no program was closed. The kernel protects it."
    [ "$disk" -gt "$memory" ]
}

close_drive() {
    local pids
    systemctl stop "$OPENER" 2>/dev/null
    { echo 1 >"$FREEZE"; } 2>/dev/null
    [ -d "$KERNEL" ] || return 0
    remember
    unmount
    [ -d "$KERNEL" ] || return 0
    mapfile -t pids < <(holders)
    if [ "$(cat "$FREEZE" 2>/dev/null)" = 1 ]; then
        echo "The drive stays open, because of: $(names "${pids[@]}"). The kernel protects it."
        return 0
    fi
    echo "No hibernation: this Linux can't protect the drive, which is in use by: $(names "${pids[@]}")." >&2
    return 1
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
            [ "$(cat "/proc/$pid/comm")" = systemd ] || pgrep -P "$pid"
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

# Ends the programs that use the drive. When the session needs one of them, all of them stay.
end_programs() {
    local pid pids session spared=()
    mapfile -t pids < <(holders)
    session="$(session_processes)"
    for pid in "${pids[@]}"; do
        ! must_live "$pid" "$session" || spared+=("$pid")
    done
    if [ ${#pids[@]} = 0 ] || [ ${#spared[@]} != 0 ]; then
        echo "The drive changed. It stays read-only until this lets go of it: $(names "${spared[@]}")."
        return
    fi
    echo "The drive changed, so the programs that used it are closed: $(names "${pids[@]}")."
    kill "${pids[@]}"
    for _ in {1..25}; do
        sleep 0.2
        # Only those of the first list: a program that came later was not checked.
        mapfile -t pids < <(holders | grep -xF "$(printf '%s\n' "${pids[@]}")")
        [ ${#pids[@]} != 0 ] || return
    done
    echo "By force, because they did not end: $(names "${pids[@]}")."
    kill -9 "${pids[@]}"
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
    local at folder options failed=
    [ -d "$KERNEL" ] || [ -s "$STATE" ] || return 0
    remember
    # A USB drive can take a moment to come back.
    for _ in {1..30}; do
        [ ! -b "$DEVICE" ] || break
        sleep 1
    done
    if [ -d "$KERNEL" ] && changed; then
        # btrfs made it read-only as Linux woke up. Otherwise, to unmount it would write the old memory.
        ! grep -q ' rw,' < <(mounts) || die "the drive changed, but is still writable. Restart Linux, and save nothing on it."
        unmount 2>/dev/null
        [ ! -d "$KERNEL" ] || end_programs
        until
            unmount 2>/dev/null
            [ ! -d "$KERNEL" ]
        do sleep 1; done
    fi
    while read -r at folder options <&3; do
        at="$(printf %b "$at")"
        mount_again "$at" "$(printf %b "$folder")" "$(printf %b "$options")" || failed+=" $at"
    done 3<"$STATE"
    rm -f "$STATE"
    [ -z "$failed" ] || die "the drive did not open again at$failed"
    echo "The drive is open."
}

install_unit() {
    [ -e "$FREEZE" ] || die "this needs Linux 6.16 or later"
    [ "$(lsblk -dno FSTYPE "$DEVICE" 2>/dev/null)" = btrfs ] || die "no btrfs has the UUID $uuid"
    ! grep -q '^/ ' < <(mounts) || die "this is the drive of the running Linux"
    install -D -m 755 "$0" "$PROGRAM"
    cat >"$UNIT" <<U
[Unit]
Description=Close the shared drive %i while Linux hibernates
DefaultDependencies=no
StopWhenUnneeded=yes
Before=systemd-hibernate.service systemd-hybrid-sleep.service systemd-suspend-then-hibernate.service

[Service]
Type=oneshot
RemainAfterExit=yes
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
    # Another drive can still use them.
    compgen -G '/etc/systemd/system/*.requires/shared-drive-sleep@*' >/dev/null || rm -f "$UNIT" "$PROGRAM"
    systemctl daemon-reload
    echo "Linux no longer closes the drive $uuid before it hibernates."
}

case "$1" in
install) install_unit ;;
remove) remove_unit ;;
close) close_drive ;;
open) open_drive ;;
esac
