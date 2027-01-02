#!/usr/bin/env bash
# Lab VMs in QEMU. Nothing here needs root, and no VM can reach the network. INTERNET=1 opens one way out:
# the web proxy 10.0.2.100:8080, which refuses this computer and private networks (tools/lab/internet.py).
#
#   tools/lab/vm.sh install NAME ISO         install Windows unattended into a new base VM; one
#                                      that never finished is started over
#   tools/lab/vm.sh resume NAME              finish an install that stopped before its last step
#   tools/lab/vm.sh run NAME JOBDIR [DISK]...
#                                      boot a throwaway copy of the base VM, run
#                                      JOBDIR/run.ps1 inside it, copy its out/ back.
#                                      Each DISK (a raw image) is attached as an extra drive.
#   tools/lab/vm.sh again RUNDIR [DISK]...   boot a VM that "run" made once more, with its disk as it is.
#                                      NEW_JOB=1 runs a job that has ended again, and keeps its old error apart. After a
#                                      power cut it runs by itself.
#                                      Before it, tools/lab/files.sh can give the job other files.
#   tools/lab/vm.sh shot DIR OUT.png         screenshot of the VM running from DIR
#
# Watch any running VM with a VNC viewer on 127.0.0.1:5900+VNC (default VNC=1, port 5901).
# A VM takes the next free port when another one has this port already.
# When Windows crashes, the VM stops and DIR/crash.log has the error's code. CRASH=pause freezes it instead.
# MEM sets the VM memory (default 6G). HYPERV=0 leaves Windows only the timers of Hyper-V. It then
# writes a dump at a blue screen, and the VM doesn't stop there. NESTED=1 lets Windows start its own hypervisor. DISK_BUS=nvme makes the system disk an NVMe one, as in a laptop.
# DISK2=FILE.qcow2 adds a second NVMe disk. The firmware's own boot list then decides what starts, or
# BOOT_DISK2=1 starts the second disk's default loader. "run" writes to FILE itself, not to a copy.
# RECORD=1 keeps every write and flush of the system disk in DIR/writes.raw, for tools/lab/lose-writes.sh.
# Each start waits until fewer than 4 VMs run on this computer: see tools/lab/place.py.
# FAILABLE=1 lets "qmp.py SOCKET fail-writes on" make the system disk refuse every write, until "off", and
# "fail-flushes N" refuse the next N flushes.
# SOUND=FILE.wav adds a sound card, and records what Windows plays. QEMU_ARGS adds QEMU arguments, split at spaces.
set -euo pipefail

. "$(dirname "$0")/env.sh"
tell_trouble
VNC="${VNC:-1}"
JOB_MB=256

start_tpm() {
    local dir="$1"
    [ "$(printf %s "$dir/tpm.sock" | wc -c)" -le 107 ] ||
        die "Linux refuses a socket path over 107 characters: set RUN_DIR or LAB to a shorter folder than $dir"
    mkdir -p "$dir/tpm"
    TPM="$dir/tpm"
    rm -f "$TPM.pid" # of a VM that still runs here
    trap stop_tpm EXIT
    (without_place swtpm socket --tpm2 --tpmstate dir="$TPM" --ctrl type=unixio,path="$TPM.sock" \
        --pid file="$TPM.pid" --daemon --terminate)
    # It goes to the background before it writes its number, and stop_tpm needs that one.
    for _ in {1..200}; do
        [ ! -s "$TPM.pid" ] || return 0
        sleep 0.05
    done
    die "the TPM did not write its number in $TPM.pid"
}

# The TPM ends by itself when QEMU does, but not when QEMU never came to it.
stop_tpm() {
    local pid
    pid="$(cat "$TPM.pid" 2>/dev/null)" || return 0
    # Another program can have this number by now.
    ! grep -qsaF "$TPM.sock" "/proc/$pid/cmdline" || kill "$pid"
}

# run_qemu TIME ARG...: runs the VM for at most this time.
run_qemu() {
    local rc=0
    # When something stops only this script, the VM goes on, and still needs its TPM.
    trap - EXIT
    timeout "$1" qemu-system-x86_64 "${@:2}" || rc=$?
    stop_tpm
    return "$rc"
}

# Prints the QEMU arguments shared by every lab VM, one per line.
base_args() {
    local dir="$1" disk="$2" cpu=host
    local machine=q35,accel=kvm
    # The marker comes from tools/lab/secure-boot.sh.
    if [ -e "$dir/secure-boot" ]; then
        machine+=,smm=on
        printf '%s\n' -global driver=cfi.pflash01,property=secure,value=on -global ICH9-LPC.disable_s3=1
        OVMF_CODE="$OVMF_CODE_SECURE"
    fi
    local sysdisk="format=qcow2,file=$disk,detect-zeroes=unmap"
    # No detect-zeroes on the recorder: QEMU 6.2 mixes up the order of its log when it records zeroes that way.
    [ -z "${RECORD:-}" ] || sysdisk="driver=blklogwrites,file.driver=qcow2,file.file.filename=$disk,file.discard=unmap,file.detect-zeroes=unmap,log.driver=file,log.filename=$dir/writes.raw"
    local sysdev=ide-hd,bus=ide.0
    [ "${DISK_BUS:-sata}" = sata ] || sysdev=nvme,serial=lab
    [ -n "${DISK2:-}" ] || sysdev+=,bootindex=1
    if [ -n "${NESTED:-}" ]; then
        # Without level=30 and -waitpkg, Windows' hypervisor hangs at start on a 13th generation Intel processor.
        cpu+=,hv_passthrough,level=30,-waitpkg
    else
        # hv_stimer gives each processor its own timer, and needs the other three. Without it, all share one chip,
        # and Windows can lose its clock.
        cpu+=,hv_time,hv_vpindex,hv_synic,hv_stimer
        [ "${HYPERV:-1}" = 0 ] || cpu+=,hv_relaxed,hv_vapic,hv_spinlocks=0x1fff,hv_crash
    fi
    local sysdrive=(-drive "if=none,id=sys,discard=unmap,$sysdisk")
    # qmp.py puts its refusals between these two layers while Windows runs.
    [ -z "${FAILABLE:-}" ] || sysdrive=(-blockdev "driver=qcow2,node-name=disk,discard=unmap,detect-zeroes=unmap,file.driver=file,file.filename=$disk"
        -blockdev "driver=raw,node-name=sys,file=disk")
    printf '%s\n' \
        -name "lab-$(basename "$dir")" \
        -machine "$machine" \
        -cpu "$cpu" \
        -smp 4 -m "${MEM:-6G}" \
        -drive "if=pflash,format=raw,readonly=on,file=$OVMF_CODE" \
        -drive "if=pflash,format=raw,file=$dir/vars.fd" \
        -chardev "socket,id=chrtpm,path=$dir/tpm.sock" \
        -tpmdev emulator,id=tpm0,chardev=chrtpm -device tpm-tis,tpmdev=tpm0 \
        "${sysdrive[@]}" \
        -device "$sysdev,drive=sys" \
        -nic "user,model=e1000e,restrict=on${INTERNET:+,guestfwd=tcp:10.0.2.100:8080-cmd:python3 -I $ROOT/tools/lab/internet.py}" \
        -device qemu-xhci -device usb-tablet \
        -action "panic=${CRASH:-shutdown}" -d guest_errors -D "$dir/crash.log" \
        -display none -vnc "127.0.0.1:$VNC,to=99" \
        -qmp "unix:$dir/qmp.sock,server=on,wait=off" \
        -serial "file:$dir/serial.log"
    # shellcheck disable=SC2086  # split at spaces on purpose
    [ -z "${QEMU_ARGS:-}" ] || printf '%s\n' $QEMU_ARGS
    [ -z "${SOUND:-}" ] || printf '%s\n' -audiodev "wav,id=sound,path=$SOUND" -device ich9-intel-hda -device hda-output,audiodev=sound
    [ -z "${DISK2:-}" ] || printf '%s\n' \
        -drive "if=none,id=sys2,file=$DISK2,format=qcow2,discard=unmap,detect-zeroes=unmap" \
        -device "nvme,serial=lab2,drive=sys2${BOOT_DISK2:+,bootindex=1}"
}

cmd_install() {
    local name="${1:?name}" iso="${2:?iso}"
    local dir="$LAB/vms/$name"
    [ ! -e "$dir/os.txt" ] || die "$name is already installed"
    [ ! -S "$dir/qmp.sock" ] || ! python3 -I "$ROOT/tools/lab/qmp.py" "$dir/qmp.sock" ping 2>/dev/null || die "$name is running"
    [ -f "$iso" ] || die "no ISO at $iso"
    mkdir -p "$dir"
    qemu-img create -q -f qcow2 "$dir/disk.qcow2" 80G
    cp "$OVMF_VARS" "$dir/vars.fd"
    xorriso -as mkisofs -quiet -J -V LABANSWER -o "$dir/answer.iso" "$ROOT/tools/lab/answer"
    echo "Installing $name from $(basename "$iso"). Watch: VNC 127.0.0.1:$((5900 + VNC))"
    # The disk boots first (bootindex 1) and is empty at the start, so the firmware falls
    # back to the DVD. After Setup's first reboot, the disk wins and Setup does not restart.
    boot_base "$dir" \
        -drive "if=none,id=dvd,media=cdrom,readonly=on,file=$iso" \
        -device ide-cd,drive=dvd,bus=ide.1,bootindex=2
}

cmd_resume() {
    local dir="$LAB/vms/${1:?name}"
    [ -f "$dir/disk.qcow2" ] || die "no VM at $dir"
    [ ! -s "$dir/os.txt" ] || die "$1 is already finished"
    boot_base "$dir"
}

# Boots a base VM until it shuts down, checks that finish.ps1 ran, then locks it.
boot_base() {
    local dir="$1"
    shift
    start_tpm "$dir"
    mapfile -t args < <(base_args "$dir" "$dir/disk.qcow2")
    run_qemu 2h "${args[@]}" "$@" \
        -drive "if=none,id=ans,media=cdrom,readonly=on,file=$dir/answer.iso" \
        -device ide-cd,drive=ans,bus=ide.2 \
        || die "the VM did not finish (QEMU exit $?)"

    # finish.ps1 sends these lines over the serial port just before it shuts the VM down.
    if grep -a '^LAB-ERROR' "$dir/serial.log"; then die "finish.ps1 failed in the VM"; fi
    tr -d '\r' <"$dir/serial.log" | sed -n 's/^LAB-OS //p' >"$dir/os.txt.part"
    [ -s "$dir/os.txt.part" ] || die "finish.ps1 did not run in the VM"
    mv "$dir/os.txt.part" "$dir/os.txt"
    chmod a-w "$dir/disk.qcow2" "$dir/vars.fd"
    echo "Base VM ready: $dir"
    cat "$dir/os.txt"
}

make_job_disk() {
    local img="$1" jobdir="$2"
    truncate -s "${JOB_MB}M" "$img"
    echo 'start=2048, type=c' | sfdisk --quiet "$img"
    mformat -i "$img@@1M" -F -v LABJOB -T $(((JOB_MB - 1) * 2048)) ::
    mmd -i "$img@@1M" ::/job
    mcopy -s -i "$img@@1M" "$jobdir"/* ::/job/
}

cmd_run() {
    local name="${1:?name}" jobdir="${2:?jobdir}"
    shift 2
    local base="$LAB/vms/$name"
    [ -f "$base/os.txt" ] || die "no finished base VM named $name"
    [ -f "$jobdir/run.ps1" ] || die "$jobdir has no run.ps1"
    # RUN_DIR lets a test keep the VM's files next to its own.
    local run="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$name-$(basename "$jobdir")}"
    mkdir -p "$run"
    # DISK_DIR puts what the VM writes somewhere else, such as in memory.
    [ -z "${DISK_DIR:-}" ] || ln -s "$DISK_DIR/disk.qcow2" "$run/disk.qcow2"
    qemu-img create -q -f qcow2 -b "$base/disk.qcow2" -F qcow2 "$run/disk.qcow2"
    cp "$base/vars.fd" "$run/vars.fd" && chmod u+w "$run/vars.fd"
    cp -r "$base/tpm" "$run/tpm"
    [ ! -e "$base/secure-boot" ] || cp "$base/secure-boot" "$run/"
    make_job_disk "$run/job.img" "$jobdir"
    echo "Running $(basename "$jobdir") on $name in $run. Watch: VNC 127.0.0.1:$((5900 + VNC))"
    boot_run "$run" "$@"
}

cmd_again() {
    local job="${1:?rundir}/job.img@@1M" old
    if [ -n "${NEW_JOB:-}" ]; then
        # Windows skips the job when this file exists.
        ! mdir -i "$job" ::/job/done >/dev/null 2>&1 || mdel -i "$job" ::/job/done
        # Windows adds to these two, so an error of the last time would count again.
        for old in status error; do
            ! mdir -i "$job" "::/out/$old.txt" >/dev/null 2>&1 || mren -o -i "$job" "::/out/$old.txt" "::/out/$old-before.txt"
            [ ! -e "$1/out/$old.txt" ] || mv "$1/out/$old.txt" "$1/out/$old-before.txt"
        done
    fi
    boot_run "$@"
}

# boot_run RUNDIR [DISK]...: boots a run's VM until it shuts down, then copies its out/ back.
boot_run() {
    local run
    run="$(realpath "$1")"
    shift
    # An NVMe disk has a command to write zeros, which would mix up QEMU's log like detect-zeroes does.
    [ -z "${RECORD:-}" ] || [ "${DISK_BUS:-sata}" = sata ] || die "RECORD=1 only works with DISK_BUS=sata"
    start_tpm "$run"
    if [ -n "${RECORD:-}" ]; then
        # The disk from before stays as it is, so the writes can be done again on it.
        local before
        before="$run/before-$(date +%s%N).qcow2"
        mv "$run/disk.qcow2" "$before"
        qemu-img create -q -f qcow2 -b "$before" -F qcow2 "$run/disk.qcow2"
        rm -f "$run/writes.raw"
        truncate -s 64G "$run/writes.raw" # sparse: QEMU can't make it grow
    fi
    mapfile -t args < <(base_args "$run" "$run/disk.qcow2")
    # shellcheck disable=SC2054  # the commas belong to QEMU
    args+=(-drive "if=none,id=job,format=raw,file=$run/job.img" -device ide-hd,drive=job,bus=ide.1)
    local bus=2 disk
    for disk in "$@"; do
        [ "$bus" -le 5 ] || die "at most 4 extra disks"
        case "$disk" in
            *.iso) args+=(-drive "if=none,id=x$bus,media=cdrom,readonly=on,file=$disk" -device "ide-cd,drive=x$bus,bus=ide.$bus") ;;
            *) args+=(-drive "if=none,id=x$bus,format=raw,file=$disk" -device "ide-hd,drive=x$bus,bus=ide.$bus") ;;
        esac
        bus=$((bus + 1))
    done

    local rc=0
    run_qemu "${RUN_TIMEOUT:-60m}" "${args[@]}" || rc=$?
    mcopy -s -n -i "$run/job.img@@1M" ::/out "$run/" 2>/dev/null || true
    ! grep -a "HV crash" "$run/crash.log" >&2 || die "Windows crashed; what the job wrote is in $run/out"
    [ "$rc" -eq 0 ] || die "QEMU exit $rc (124 means the run timed out); partial output in $run/out"
    echo "Run finished: $run"
    # Windows makes "done" after the last start of the job. "status.txt" can be from an earlier start.
    # ASLEEP=1: the job hibernates Windows, so it has not finished yet.
    [ -n "${ASLEEP:-}" ] || { [ -f "$run/out/status.txt" ] && mdir -i "$run/job.img@@1M" ::/job/done >/dev/null 2>&1; } ||
        die "the VM stopped, but the job never finished; see $run"
    [ -f "$run/out/status.txt" ] || return 0
    # Windows PowerShell writes UTF-16.
    ! tr -d '\0\r' <"$run/out/status.txt" | grep -a 'exit-error' >&2 || die "the job failed; see $run/out"
}

cmd_shot() {
    python3 -I "$ROOT/tools/lab/qmp.py" "${1:?dir}/qmp.sock" screenshot "${2:?out.png}" ||
        die "no screenshot of $1"
}

case "${1:-}" in
    # This starts the script again, with the same number, once there is a place.
    install | resume | run | again) [ "${WOB_PLACE:-}" = "$$" ] || LAB="$LAB" exec "$ROOT/tools/lab/place.py" "$0" "$@" ;;
esac
case "${1:-}" in
    install) shift; find_ovmf; cmd_install "$@" ;;
    resume) shift; find_ovmf; cmd_resume "$@" ;;
    run) shift; find_ovmf; cmd_run "$@" ;;
    again) shift; find_ovmf; cmd_again "$@" ;;
    shot) shift; cmd_shot "$@" ;;
    *) sed -n '2,/^set /{/^set /d;p}' "$0"; exit 1 ;;
esac
