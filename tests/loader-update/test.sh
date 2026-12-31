#!/usr/bin/env bash
# Updates the boot loader from Windows, with Secure Boot on. The key of the PC is on a Linux disk, as sbctl keeps it.
# Passes when nothing changes without the key, and Windows then starts with the new loader, signed with that key.
# Usage: tests/loader-update/test.sh VM      (a VM with Secure Boot from tools/lab/secure-boot.sh)
# The new loader is the build of BUILD=NAME, and has to be another one than the VM's.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
VM="${1:?usage: test.sh VM}"
[ -e "$LAB/vms/$VM/secure-boot" ] || die "$VM has Secure Boot off"
NEW="$LAB/bootloader${BUILD:+-$BUILD}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-loader-update}"
PC="$LAB/vms/$VM-with-key" # the same VM, and its firmware also trusts the new key
mkdir -p "$RUN/job"
mkdir "$PC"
trap 'rm -rf "$PC" "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/linux.img" "$RUN/linux"' EXIT

# key FOLDER: a key and a certificate like those of sbctl, which have no marks for what they may sign.
key() {
    mkdir -p "$1"
    printf '[req]\ndistinguished_name=name\nprompt=no\n[name]\nO=Platform Key\nCN=Database Key\n' >"$RUN/key.cnf"
    openssl req -x509 -config "$RUN/key.cnf" -newkey rsa:4096 -noenc -sha256 -days 1825 \
        -keyout "$1/db.key" -out "$1/db.pem" 2>/dev/null
    chmod 600 "$1/db.key"
}
key "$RUN/linux/old/db" # one that the firmware doesn't trust
key "$RUN/linux/root/var/lib/sbctl/keys/db"
truncate -s 300M "$RUN/linux.img"
mkfs.btrfs -q --rootdir "$RUN/linux" "$RUN/linux.img" >/dev/null

cp -R "$LAB/vms/$VM/"{tpm,freeldr.ini,os.txt,secure-boot} "$PC/"
qemu-img create -q -f qcow2 -b "$LAB/vms/$VM/disk.qcow2" -F qcow2 "$PC/disk.qcow2"
uvx --quiet --from virt-firmware==26.12.1 virt-fw-vars -i "$LAB/vms/$VM/vars.fd" -o "$PC/vars.fd" \
    --add-db "$(uuidgen)" "$RUN/linux/root/var/lib/sbctl/keys/db/db.pem" 2>/dev/null

# The program's own test does the update, because a whole one needs a release.
TESTS=1 "$ROOT/apps/updater/build.sh" "$RUN/job/loader-test.exe"
cp "$HERE/job/run.ps1" "$RUN/job/"
cp "$NEW/quibble.efi" "$RUN/job/loader.efi"
cp "$NEW/btrfs.efi" "$RUN/job/"
grep -aoE '[0-9a-f]{7,}[+]? 20[0-9]{2}-[0-9]{2}-[0-9]{2}' "$NEW/quibble.efi" | head -n 1 >"$RUN/job/version.txt"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM-with-key" "$RUN/job" "$RUN/linux.img" >"$RUN/vm.log" 2>&1 ||
    die "Windows did not finish; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" | tee "$RUN/results.txt"
grep -qx 'second done' "$RUN/results.txt" || die "FAIL: the second start did not finish"
! grep -q '^FAIL' "$RUN/results.txt" || die "FAIL: see above"
echo "PASS: Windows signed the new boot loader with the key of the PC, and started with it"
