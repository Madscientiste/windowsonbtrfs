#!/usr/bin/env bash
# A real Arch, with its systemd and udisks, hibernates with tools/shared-drive-sleep.sh installed. Another system writes
# to the shared drive, then Arch wakes up. tests/README.md lists the cases.
# Usage: tests/shared-drive-sleep/test.sh [CASE]...
#        WINDOWS=VM tests/shared-drive-sleep/test.sh idle-fstab   (a Windows with our driver makes the change)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-shared-drive-sleep}"
mkdir -p "$RUN"
TMP="$(mktemp -d -p "$RUN" sleep-XXXXXX)"
trap 'rm -rf "$TMP"' EXIT
CASES=("$@")
[ $# != 0 ] || CASES=(idle-fstab idle-udisks idle-auto busy-changed busy-session busy-same busy-unprotected absent busy-log busy-outside busy-container)

PKG="$LAB/cache/arch-kernel/linux-7.3.11.arch1-2-x86_64.pkg.tar.zst"
fetch https://archive.archlinux.org/packages/l/linux/linux-7.3.11.arch1-2-x86_64.pkg.tar.zst \
    a26197d0d41e819ac89554e80f9383137c5e7e8441145ac5bd81e28d14beec82 "$PKG"
tar --zstd -xOf "$PKG" usr/lib/modules/7.3.11-arch1-2/vmlinuz >"$TMP/vmlinuz"
IMAGE="$LAB/cache/arch-sleep-$(sha256sum "$HERE/image.sh" | cut -c1-8)"
if [ ! -f "$IMAGE/arch.raw" ]; then
    mkdir -p "$IMAGE"
    docker run --rm --cpus 2 -v "$IMAGE:/out" -v "$HERE/image.sh:/image.sh:ro" \
        archlinux@sha256:2ae190ae22928877ca9c8c3b6f4843db3462597fea2c376958402e05715f731c /image.sh "$(id -u):$(id -g)"
fi
tar -cf "$TMP/job.tar" -C "$HERE/guest" . -C "$ROOT/tools" shared-drive-sleep.sh

boot() { # boot CASE KERNEL-ARGUMENTS [DISK-OPTION]
    timeout 90 qemu-system-x86_64 -name lab-sleep -machine q35,accel=kvm -cpu host -smp 2 -m 2G -display none -no-reboot -nic none \
        -kernel "$TMP/vmlinuz" -append "console=ttyS0 root=/dev/vda rw init=/usr/lib/systemd/systemd systemd.mask=serial-getty@ttyS0.service panic=-1 $2" -monitor none \
        -chardev "file,id=log,append=on,path=$RUN/$1.log" -serial chardev:log \
        -drive "file=$TMP/root.qcow2,if=virtio,format=qcow2${3:-}" -drive "file=$TMP/swap.raw,if=virtio,format=raw" \
        -drive "file=$TMP/shared.raw,if=virtio,format=raw" -drive "file=$TMP/job.tar,if=virtio,format=raw,readonly=on" \
        </dev/null || true
    # The rest of the script looks for whole lines.
    sed -i 's/\r$//' "$RUN/$1.log"
}
saves() { # the number of saves, and where the log is
    echo "STEP SAVES $1 $(dd if="$TMP/shared.raw" bs=4096 skip=272 count=1 status=none | od -An -tu8 -j72 -N32 | xargs)"
}
change() { # change CASE UUID [STEP]
    local step="${3:-write}" vm
    [ "$1" != busy-log ] || step="${3:-cut}"
    if [ -z "${WINDOWS:-}" ]; then
        # The sleeping Arch still needs its own disk as it was.
        boot "$1" "lab.case=other-$step" ,snapshot=on
        return
    fi
    mkdir -p "$TMP/job"
    cp "$HERE/windows/run.ps1" "$ROOT/tools/share-drive.ps1" "$TMP/job/"
    echo "$2" >"$TMP/job/uuid.txt"
    echo "$step" >"$TMP/job/step.txt"
    rm -rf "$RUN/$1-vm"
    MEM=4G RUN_DIR="$RUN/$1-vm" "$ROOT/tools/lab/vm.sh" run "$WINDOWS" "$TMP/job" "$TMP/shared.raw" >"$RUN/$1-windows.log" 2>&1 &
    vm=$!
    while kill -0 $vm 2>/dev/null; do
        [ "$step" != cut ] || ! grep -aqs 'lost power' "$RUN/$1-vm/serial.log" ||
            python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/$1-vm/qmp.sock" quit || true
        sleep 0.2
    done
    wait $vm || true
    tr -d '\r' <"$RUN/$1-vm/serial.log" | sed -n 's/^WIN /STEP /p' >>"$RUN/$1.log"
    rm -f "$RUN/$1-vm/disk.qcow2"
}
run_case() {
    local uuid sectors=2097152
    rm -f "$TMP"/*.raw "$TMP/root.qcow2"
    qemu-img create -q -f qcow2 -F raw -b "$IMAGE/arch.raw" "$TMP/root.qcow2"
    truncate -s 2G "$TMP/swap.raw"
    mkswap "$TMP/swap.raw" >/dev/null 2>&1
    truncate -s $((sectors * 512)) "$TMP/part.raw"
    mkfs.btrfs -q -L shared "$TMP/part.raw"
    uuid="$(btrfs inspect-internal dump-super "$TMP/part.raw" | awk '$1 == "fsid" { print $2 }')"
    truncate -s $(((sectors + 4096) * 512)) "$TMP/shared.raw"
    echo "start=2048, size=$sectors, type=L" | sfdisk -q --label gpt "$TMP/shared.raw"
    dd if="$TMP/part.raw" of="$TMP/shared.raw" bs=1M seek=1 conv=notrunc,sparse status=none
    # Otherwise the folders that Windows makes on a new drive are the change.
    [ -z "${WINDOWS:-}" ] || [ "$1" != busy-log ] || change "$1" "$uuid" first
    boot "$1" "resume=/dev/vdb lab.case=$1"
    if [ "$1" != busy-unprotected ]; then
        ! grep -aq '^STEP AWAKE' "$RUN/$1.log" || echo "FAIL: $1 did not hibernate"
        case "$1" in busy-same | absent) ;; *)
            saves before >>"$RUN/$1.log"
            change "$1" "$uuid"
            saves after >>"$RUN/$1.log"
            ;;
        esac
        boot "$1" "resume=/dev/vdb lab.case=$1"
        [ "$(grep -ac '^STEP HIBERNATING' "$RUN/$1.log")" = 1 ] || echo "FAIL: $1 started again instead of waking up"
    fi
    dd if="$TMP/shared.raw" of="$TMP/part.raw" bs=1M skip=1 count=$((sectors / 2048)) conv=sparse status=none
    btrfs check --readonly --check-data-csum "$TMP/part.raw" >"$RUN/$1-check.txt" 2>&1 && echo "STEP CHECK clean" >>"$RUN/$1.log" ||
        echo "STEP CHECK errors" >>"$RUN/$1.log"
    sed -n "s/^STEP /$1: /p" "$RUN/$1.log"
}
want() { # want CASE LINE...
    local case="$1" line
    shift
    for line in "$@"; do grep -aq "^STEP $line" "$RUN/$case.log" || echo "FAIL: $case did not show: $line"; done
}
journal() { grep -aq "^JOURNAL .*$2" "$RUN/$1.log" || echo "FAIL: the journal of $1 does not say: $2"; }

for case in "${CASES[@]}"; do
    run_case "$case"
    want "$case" 'CHECK clean' 'BYSTANDER runs' 'REMOVE clean'
    [ "$case" = absent ] || want "$case" 'DRIVE writable' 'LINUX-FILES right' 'NEW-WRITE ok'
    case "$case" in idle* | busy-changed | busy-session | busy-outside | busy-container) want "$case" 'OTHER-FILES right' ;; esac
    case "$case" in
    idle-udisks) want "$case" 'EJECT ok' ;;
    busy-changed)
        want "$case" 'PLAYER ended'
        journal "$case" 'are closed: music-player ([0-9]*), music-player'
        journal "$case" 'By force, because they did not end: music-player ([0-9]*)\.'
        ;;
    busy-session) want "$case" 'SPARED a desktop service' 'SPARED a login shell and a screen' 'PROGRAM-WRITES refused' 'PLAYER ended' ;;
    busy-log)
        want "$case" 'OTHER-WROTE one file' 'PLAYER ended'
        grep -aq '^DMESG .*emergency shutdown' "$RUN/$case.log" || echo "FAIL: $case did not cut the old memory off"
        ;;
    busy-outside) want "$case" 'SPARED programs' ;;
    busy-container) want "$case" 'VISIBLE and read-only' 'CLOSED the last program' ;;
    busy-same) want "$case" 'PLAYER runs' 'PROGRAM-WRITES ok' ;;
    busy-unprotected)
        want "$case" 'PLAYER runs' 'PROGRAM-WRITES ok'
        journal "$case" 'No hibernation: this Linux'
        ! grep -aq '^JOURNAL .*Performing sleep' "$RUN/$case.log" || echo "FAIL: $case hibernated without protection"
        ;;
    absent) want "$case" 'DRIVE closed' ;;
    esac
done | tee "$RUN/result.txt"
! grep -q '^FAIL' "$RUN/result.txt" || die "FAIL: see $RUN/result.txt"
echo "PASS: after each hibernation, Linux showed the shared drive as it was on the disk, and nothing was damaged"
