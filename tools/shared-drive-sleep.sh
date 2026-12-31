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
# The mounts. Beside it, .trims: how btrfs trims, while that is stopped. .compare: the drive can be frozen, and nothing may
# thaw it or trim it before it is compared. .changed: another system wrote. .automounts: the units that are stopped.
# .owner: the process that keeps the drive closed. Memory keeps these files during hibernation, and a restart removes them.
STATE="/run/shared-drive-sleep/$uuid"
# btrfs makes the ID of each file's file system from the UUID. Only its last 8 digits differ between subvolumes.
printf -v ID %x $((0x${uuid:0:8} ^ 0x${uuid:19:4}${uuid:24:4}))
FREEZE=/sys/power/freeze_filesystems

die() {
    echo "error: $*" >&2
    exit 1
}

new_kernel() { printf '%s\n' 7.1 "$(uname -r)" | sort -VC; }

disk() { echo "/dev/$(ls "$KERNEL/devices")"; }

# Each place that shows the drive: its path, the folder of the drive it shows, and its options. Not a place that something
# else covers, because its path leads to another file system.
mounts() {
    local at rest
    [ -d "$KERNEL" ] || return 0
    findmnt -rn -t btrfs -S "$(disk)" -o TARGET,FSROOT,OPTIONS | while read -r at rest; do
        [[ "$(stat -fc %i "$(printf %b "$at")")" != "$ID"???????? ]] || echo "$at $rest"
    done
}

super_options() { findmnt -rn -t btrfs -S "$(disk)" -o FS-OPTIONS | sed -n 1p; }

# on_drive CALL: sync, freeze, shutdown, thaw, or discard=no, sync or async. It opens one folder of the note, checks its
# UUID, and uses only that open folder. After "shutdown", btrfs refuses everything and writes nothing more, not even its log.
on_drive() {
    local paths at
    mapfile -t paths < <(while read -r at _; do printf '%b\n' "$at"; done <"$STATE")
    # shellcheck disable=SC2016
    perl -e '
        my ($uuid, $call, $options, @paths) = @ARGV;
        my %number = (sync => 0x9408, freeze => 0xC0045877, thaw => 0xC0045878, shutdown => 0x8004587D);
        my ($info, $without_log, $here, $key) = ("\0" x 1024, pack("L", 2), "", "discard");
        for my $path (@paths) {
            open(my $folder, "<", $path) or next;
            next if !ioctl($folder, 0x8400941F, $info) || unpack("x16 H32", $info) ne $uuid;
            if ($call =~ s/^discard=//) {
                # fspick and fsconfig change this one option, and nothing of the mounts. Only noacl gets lost without help.
                my ($change, $no, $noacl) = (syscall(433, fileno($folder), $here, 8), "no$key", "noacl");
                exit 1 if $change < 0 || $options =~ /,noacl/ && syscall(431, $change, 0, $noacl, 0, 0);
                exit 1 if $call eq "no" ? syscall(431, $change, 0, $no, 0, 0) : syscall(431, $change, 1, $key, $call, 0);
                exit(syscall(431, $change, 7, 0, 0, 0) != 0);
            }
            # "thaw" says EINVAL when nothing was frozen.
            ioctl($folder, $number{$call}, $without_log) or $call eq "thaw" && $!{EINVAL} or die "$call: $!\n";
            exit;
        }
        die "no folder shows the drive\n"' "${uuid//-/}" "$1" "$(super_options)" "${paths[@]}"
}

# Whether another system wrote, and the drive is still open as it was before. A drive that opened again has another number.
# When one of the two numbers can't be read, it counts as old.
is_old() {
    local noted
    [ -e "$STATE.changed" ] && [ -d "$KERNEL" ] || return 1
    read -r noted <"$STATE.changed"
    [ -z "$noted" ] || [ "$(stat -c %i "$KERNEL" 2>/dev/null || echo "$noted")" = "$noted" ]
}

# Adds the mounts to the note. An older note is of a drive that did not open again yet, so it stays.
remember() { {
    cat "$STATE" 2>/dev/null
    mounts
} | awk '!seen[$1]++' >"$STATE.new" && mv "$STATE.new" "$STATE"; }

# The number of each process that has a file or its working folder on the drive. "?" when the search got no answer.
users() {
    {
        timeout -k 2 10 find /proc/[0-9]*/{cwd,root,exe,fd,map_files} -lname '/*' -exec stat -fLc '%i %n' {} + 2>/dev/null
        # On a new line, because the search can stop in the middle of one.
        [ $? -lt 124 ] || printf '\n?\n'
    } | awk -v id="$ID" '$0 == "?"; $1 ~ "^" id "........$" { split($2, part, "/"); print part[3] }' | sort -u
}

# One process of each container that has the drive mounted for itself, so that "umount" here does not reach it.
containers() {
    local pid
    awk -v drive=" - btrfs $(disk) " '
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
        if [ "$pid" = "?" ]; then
            list+="${list:+, }maybe more programs, because the search stopped at a network drive that does not answer"
        else
            ! name="$(cat "/proc/$pid/comm" 2>/dev/null)" || list+="${list:+, }$name ($pid)"
        fi
    done
    echo "${list:-something that is no program, such as a disk image that is read-only}"
}

# Files that the kernel itself has open on the drive: disk images that can be written, and swap. Once the drive is frozen,
# the kernel would wait forever to freeze the file system inside such an image.
kernel_files() {
    local loop device inode file
    for loop in /sys/block/loop*/loop; do
        [ "$(cat "${loop%/loop}/ro" 2>/dev/null)" = 0 ] || continue
        read -r device inode < <(losetup -nO BACK-MAJ:MIN,BACK-INO "/dev/$(basename "${loop%/loop}")")
        # A file on btrfs has a device number that starts with 0.
        [[ "$device" != [1-9]* ]] || continue
        file="$(cat "$loop/backing_file")"
        # A file that can't be found, such as a deleted one, counts as one on the drive. So does one that a FUSE program shows.
        [ "$(timeout 5 stat -Lc %i "$file" 2>/dev/null)" = "$inode" ] &&
            [[ "$(timeout 5 stat -fLc '%i %T' "$file")" != @("$ID"????????\ *|*\ fuse*) ]] ||
            echo "$(basename "${loop%/loop}") ($file)"
    done
    awk '$2 == "file" { print $1 }' /proc/swaps | while read -r file; do
        [[ "$(stat -fLc %i "$(printf %b "$file")")" != "$ID"???????? ]] || echo "the swap file $file"
    done
}

# In words of 8 bytes. Word 9 is the number of saves, 12 the place of the log, and 17 the number of partitions.
superblock() { dd if="$1" iflag=direct bs=4096 skip=16 count=1 2>/dev/null | od -An -v -tu8 -w4096; }

fstrim_program() { readlink -e "$(command -v fstrim)"; }

# A trim after waking up would follow the old memory, and wipe what the other system wrote. Freezing does not stop trims.
# btrfs itself stops with "nodiscard". It never refuses the program fstrim, so nothing can start that one meanwhile.
# discard_max_bytes of the disk is no way: once it is 0, Linux 7.1 and later take no other number until a restart.
stop_trims() {
    local program mode
    mode="$(super_options | sed -n 's/^rw,.*\(discard[^,]*\).*/\1/p')"
    touch "$STATE.trims" "$STATE.compare" || return 1
    [ -z "$mode" ] || echo "$mode" >"$STATE.trims" || return 1
    if program="$(fstrim_program)"; then
        mountpoint -q "$program" || mount --bind /dev/null "$program" || return 1
        pkill -x fstrim
    fi
    [ -z "$mode" ] || on_drive discard=no
}

allow_trims() {
    local program mode
    [ ! -e "$STATE.compare" ] || die "the drive was not compared, so trims stay off."
    program="$(fstrim_program)" && mountpoint -q "$program" && umount "$program"
    mode="$(cat "$STATE.trims" 2>/dev/null)"
    [ -z "$mode" ] || [ -e "$STATE.changed" ] || [ ! -d "$KERNEL" ] ||
        on_drive "discard=$([ "$mode" = discard ] && echo sync || echo async)"
    rm -f "$STATE.trims"
}

is_kept_closed() { grep -qs "$uuid" "/proc/$(cat "$STATE.owner" 2>/dev/null)/cmdline"; }

# Until this service of systemd ends, nothing can open the drive: a process owns the partition, and btrfs needs that itself.
# An automount would fail, and then give up. So it stops too.
keep_closed() {
    local unit what
    [ ! -d "$KERNEL" ] || return 1
    ! is_kept_closed || return 0
    while read -r unit _; do
        what="$(systemctl show -P What "${unit%.automount}.mount")"
        [ "$(readlink -f "$what")" = "$(readlink -f "$DEVICE")" ] || continue
        echo "$unit" >>"$STATE.automounts" || return 1
        # Without the units that need it, such as local-fs.target.
        systemctl --job-mode=ignore-dependencies stop "$unit"
    done < <(systemctl list-units --plain --no-legend --state=active -t automount)
    # shellcheck disable=SC2016
    perl -e '
        use Fcntl;
        sysopen(my $partition, $ARGV[0], O_RDONLY | O_EXCL) or exit 1;
        my $child = fork // exit 1;
        if ($child) { print $child; exit }
        sleep' "$DEVICE" >"$STATE.owner" 3<&-
}

# Makes a drive that is open ready for the freeze, or says why not.
protect() {
    local files task
    [ ! -e "$STATE.changed" ] || [ -s "$STATE.changed" ] || die "No hibernation: the drive may have changed."
    # After a change, the drive is already read-only and without trims, and stays so.
    ! is_old || return 0
    # The drive opened again, but "open" was stopped before its end.
    rm -f "$STATE.changed"
    files="$(
        kernel_files
        # Their files are open in a program, and it is not known which.
        for file in /sys/block/nbd*/pid /sys/block/ublkb*; do [ ! -e "$file" ] || cut -d/ -f4 <<<"$file"; done
    )"
    [ -z "$files" ] || die "No hibernation: first unmount or switch off ${files//$'\n'/, }."
    # The freeze would wait until the end of a balance, and block every program that writes.
    task="$(cat "$KERNEL/exclusive_operation")"
    [[ "$task" = none || "$task" = *paused ]] || die "No hibernation: btrfs is busy with this task: $task."
    new_kernel && [ "$(cat "$FREEZE" 2>/dev/null)" = 1 ] || die "No hibernation: this needs Linux 7.1 or later."
    remember || die "No hibernation: can't note where the drive is open."
    # First a save, because the freeze gets little time. It changes nothing when no folder shows the drive.
    if [ ! -c /dev/snapshot ] || { [ ! -e "$STATE.compare" ] && ! on_drive sync; } || ! stop_trims; then
        die "No hibernation: the drive can't be protected."
    fi
}

close_drive() {
    local pids files
    systemctl stop "$OPENER" 2>/dev/null
    { echo 1 >"$FREEZE"; } 2>/dev/null
    mkdir -p "${STATE%/*}"
    [ -b "$DEVICE" ] || [ -d "$KERNEL" ] || return 0
    # The last "open" can have stopped before this.
    compare
    files="$([ ! -d "$KERNEL" ] || kernel_files)"
    [ -z "$files" ] || die "No hibernation: first unmount or switch off ${files//$'\n'/, }."
    remember || die "No hibernation: can't note where the drive is open."
    # Something can open it again before it is kept closed.
    for _ in 1 2 3; do
        unmount || break
        ! keep_closed || return 0
    done
    [ -d "$KERNEL" ] || die "No hibernation: a program uses the partition itself, so the drive can't be kept closed."
    protect
    mapfile -t pids < <(
        users
        containers
    )
    echo "The drive stays open, because of: $(names "${pids[@]}"). It is frozen during hibernation."
}

# Right before the computer sleeps. systemd has stopped the programs of the users, but not its own services. Whatever
# "close" did: a drive that is open now gets frozen until it is compared.
before_sleep() {
    local blocker
    [ -d "$KERNEL" ] || { [ -b "$DEVICE" ] && ! is_kept_closed; } || return 0
    mkdir -p "${STATE%/*}"
    # While something has this open, Linux can't hibernate. So when this hook fails or is killed, the computer stays on.
    exec 3</dev/snapshot
    sleep infinity &
    blocker=$!
    for _ in {1..10}; do
        ! keep_closed || break
        if [ -d "$KERNEL" ]; then
            protect
            is_old || on_drive freeze || die "No hibernation: can't freeze the drive."
            break
        fi
        sleep 0.2
    done
    [ -d "$KERNEL" ] || is_kept_closed || die "No hibernation: the drive can't be kept closed."
    kill "$blocker"
    wait "$blocker"
}

# Compares the drive with the memory of Linux, then thaws it. "open" does it when the hook did not get that far.
compare() {
    local disk memory
    [ -e "$STATE.compare" ] || return 0
    if [ -d "$KERNEL" ]; then
        # systemd stops a slow hook, but its freeze goes on. This waits for it, and fails as the drive is frozen already.
        on_drive freeze 2>/dev/null
        read -ra disk < <(superblock "$(disk)")
        memory="$(cat "$KERNEL/generation")"
        # Frozen, the drive has no log.
        if [ "${disk[9]:-} ${disk[12]:-}" != "$memory 0" ]; then
            # The kernel makes the drive read-only when the number of saves is another one. A Linux that lost power can
            # leave files in the log only, with the same number.
            if { [ "${disk[9]:-$memory}" = "$memory" ] && ! on_drive shutdown; } ||
                { ! stat -c %i "$KERNEL" >"$STATE.changed" && [ ! -e "$STATE.changed" ]; }; then
                die "the drive changed, and stays frozen until a restart."
            fi
        fi
        on_drive thaw || die "the drive stays frozen until a restart."
    fi
    rm -f "$STATE.compare"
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
    [ "$1" != "?" ] || return 0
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
    # An automount opens it now. Otherwise "mount" would open it a second time, on top of that.
    stat -- "$1/." >/dev/null 2>&1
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

# Whether a program can save there. The folder does not exist, so this changes nothing. On a frozen drive it waits.
can_save() { [[ "$(LC_ALL=C rmdir "$1/.shared-drive-sleep" 2>&1)" = *"No such file"* ]]; }

open_drive() {
    local at folder options failed="" said="" unit
    compare
    # The disk can take a moment to come back.
    for _ in {1..30}; do
        [ -s "$STATE" ] && [ ! -b "$DEVICE" ] || break
        sleep 1
    done
    if [ -s "$STATE" ] && [ ! -b "$DEVICE" ]; then
        allow_trims
        die "the drive is missing, so it did not open again. No program was closed."
    fi
    # It stops being old when somebody opens it again by hand.
    while is_old && ! unmount 2>/dev/null; do
        end_programs
        sleep 2
    done
    allow_trims
    [ ! -e "$STATE.automounts" ] || while read -r unit; do systemctl start "$unit"; done <"$STATE.automounts"
    while read -r at folder options <&3; do
        at="$(printf %b "$at")"
        mount_again "$at" "$(printf %b "$folder")" "$(printf %b "$options")" &&
            { [[ "$options" = ro,* ]] || can_save "$at"; } || failed+=" $at"
    done 3< <(cat "$STATE" 2>/dev/null)
    [ ! -s "$STATE" ] || [ -n "$failed" ] || echo "The drive is open."
    rm -f "$STATE" "$STATE".*
    [ -z "$failed" ] || die "the drive did not open again at$failed"
}

install_unit() {
    local block other udisks
    new_kernel || die "this needs Linux 7.1 or later"
    [ "$(lsblk -dno FSTYPE "$DEVICE" 2>/dev/null)" = btrfs ] || die "no btrfs has the UUID $uuid"
    # With the disk below it, also when the drive is encrypted.
    ! grep -q 'usb\|1' < <(lsblk -sno TRAN,HOTPLUG "$DEVICE") ||
        die "this is a USB or removable drive. Only an internal drive works."
    read -ra block < <(superblock "$DEVICE")
    [ "${block[17]:-}" = 1 ] || die "this btrfs has more than one partition"
    ! grep -q '^/ ' < <(mounts) || die "this is the drive of the running Linux"
    other="$(compgen -G '/etc/systemd/system/systemd-hibernate.service.requires/shared-drive-sleep@*' | grep -v "$uuid")"
    [ -z "$other" ] || die "only one drive works. Remove the other one first: ${other##*/}"
    command -v perl >/dev/null || die "this needs perl"
    udisks="$(busctl get-property org.freedesktop.UDisks2 /org/freedesktop/UDisks2/Manager org.freedesktop.UDisks2.Manager \
        Version 2>/dev/null | tr -dc 0-9.)"
    [ -z "$udisks" ] || printf '%s\n' 2.11 "$udisks" | sort -VC ||
        echo "warning: udisks $udisks is older than 2.11. After hibernation, a user can't eject a drive that it opened."
    install -D -m 755 "$0" "$PROGRAM"
    cat >"$HOOK" <<H || die "can't write $HOOK"
#!/bin/sh
# Windows can't start during a normal suspend.
case "\${SYSTEMD_SLEEP_ACTION:-\$2}" in suspend | suspend-after-failed-hibernate) exit ;; esac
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
    [ -e "$HOOK" ] || die "it is not installed for the drive $uuid"
    systemctl disable -q "shared-drive-sleep@$uuid.service"
    rm -f "$HOOK" "$UNIT" "$PROGRAM"
    systemctl daemon-reload
    echo "Linux no longer closes the drive $uuid before it hibernates."
}

case "$1" in
install) install_unit ;;
remove) remove_unit ;;
close) close_drive ;;
pre) before_sleep ;;
post) compare ;;
open) open_drive ;;
esac
