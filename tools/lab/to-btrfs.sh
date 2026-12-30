#!/usr/bin/env bash
# Make a base VM that boots Windows from btrfs through Quibble, from an NTFS base VM.
# Usage: tools/lab/to-btrfs.sh VM
# Output: a new base VM named VM-btrfs-converted, for tools/lab/vm.sh run
# BUILD=NAME takes the loader and the converter that were built with the same BUILD, and names the VM
# VM-btrfs-converted-NAME. Running it again then replaces that VM.
#
# Needs system/bootloader/build.sh and tools/converter/build.sh first. Needs no root: every step
# works on disk image files.
set -euo pipefail
. "$(dirname "$0")/env.sh"
use_btrfs_progs
find_ovmf

SRC="${1:?usage: to-btrfs.sh VM}"
QUIBBLE="$LAB/bootloader${BUILD:+-$BUILD}"
BASE="$LAB/vms/$SRC"
NEW_VM="$SRC-btrfs-converted${BUILD:+-$BUILD}"
DST="$LAB/vms/$NEW_VM"
N2B="$LAB/tools/ntfs2btrfs${BUILD:+-$BUILD}/ntfs2btrfs"
[ -f "$BASE/os.txt" ] || die "no finished base VM named $SRC"
! grep -q "Windows 10" "$BASE/os.txt" || die "our boot loader does not start Windows 10"
[ -f "$QUIBBLE/quibble.efi" ] || die "no boot loader in $QUIBBLE: run ${BUILD:+BUILD=$BUILD }system/bootloader/build.sh first"
[ -x "$N2B" ] || die "no converter at $N2B: run ${BUILD:+BUILD=$BUILD }tools/converter/build.sh first"
can_replace "$NEW_VM"

# Everything is built in a temp folder on the lab's own disk, removed however the script ends.
TMP="$(mktemp -d -p "$LAB" to-btrfs.XXXX)"
trap 'rm -rf "$TMP"' EXIT
NEW="$TMP/new"
mkdir "$NEW"

echo "[1/5] Installing WinBtrfs in a copy of $SRC"
pack_winbtrfs "$TMP/job"
mv "$TMP/job/install-winbtrfs.ps1" "$TMP/job/run.ps1"
# Fast Startup turns each shutdown into a hibernation, and Linux could then change the disk under the
# saved session. A VM made before finish.ps1 turned it off still has it on.
cat >>"$TMP/job/run.ps1" <<'PS'
Set-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power' HiberbootEnabled 0
PS
RUN_DIR="$TMP/run" "$ROOT/tools/lab/vm.sh" run "$SRC" "$TMP/job"
if ! tr -d '\0' <"$TMP/run/out/status.txt" | grep -q exit-ok; then
    tr -d '\0' <"$TMP/run/out/error.txt" >&2
    die "WinBtrfs did not install"
fi

echo "[2/5] Splitting the disk"
OVERLAY="$TMP/run/disk.qcow2"
SIZE="$(qemu-img info --output=json "$OVERLAY" | jq '."virtual-size"')"
# extract OFFSET LENGTH FILE: copies a range of the VM disk into a sparse raw file.
extract() {
    qemu-img convert -O raw --image-opts \
        "driver=raw,offset=$1,size=$2,file.driver=qcow2,file.file.filename=$OVERLAY" "$3"
}
extract 0 $((1024 * 1024)) "$TMP/head.raw"
truncate -s "$SIZE" "$TMP/head.raw"
# The copy lacks the backup partition table at the end of the disk, so sfdisk warns.
sfdisk --dump "$TMP/head.raw" >"$TMP/table.txt" 2>/dev/null
read -r ESP START SECTORS < <(sfdisk --json "$TMP/head.raw" 2>/dev/null |
    jq -r '.partitiontable.partitions | "\(.[0].start) \(.[2].start) \(.[2].size)"')
extract 0 $((START * 512)) "$TMP/disk.raw"
extract $((START * 512)) $((SECTORS * 512)) "$TMP/windows.raw"
truncate -s 0 "$OVERLAY" # not needed any more, and the next steps need the space

echo "[3/5] Converting the Windows partition to btrfs"
"$N2B" "$TMP/windows.raw" >"$NEW/ntfs2btrfs.log" 2>&1 || { tail -c 2000 "$NEW/ntfs2btrfs.log" >&2; die "ntfs2btrfs failed"; }
btrfs check --readonly "$TMP/windows.raw" >"$NEW/check.txt" 2>&1 || { tail -20 "$NEW/check.txt" >&2; die "btrfs check failed after the conversion"; }
# btrfs check knows nothing about the content, so compare system files with their signatures.
mkdir "$TMP/files"
btrfs restore --path-regex '^/(|Windows(|/System32(|/ntoskrnl\.exe|/drivers(|/[^/]*\.sys))))$' \
    "$TMP/windows.raw" "$TMP/files" >/dev/null
python3 -I "$ROOT/tools/lab/check-signatures.py" "$TMP/files/Windows/System32/ntoskrnl.exe" \
    "$TMP"/files/Windows/System32/drivers/*.sys || die "the conversion damaged system files"
UUID="$(btrfs inspect-internal dump-super "$TMP/windows.raw" | awk '$1 == "fsid" { print $2 }')"

echo "[4/5] Building the new disk with our boot loader"
truncate -s "$SIZE" "$TMP/disk.raw"
sfdisk --quiet "$TMP/disk.raw" <"$TMP/table.txt"
# On a btrfs host the new disk shares the partition's blocks, which takes no extra space.
python3 -I - "$TMP/windows.raw" "$TMP/disk.raw" $((START * 512)) <<'PY' 2>/dev/null ||
import fcntl, struct, sys
FICLONERANGE = 0x4020940D
with open(sys.argv[1], "rb") as src, open(sys.argv[2], "r+b") as dst:
    fcntl.ioctl(dst, FICLONERANGE, struct.pack("qQQQ", src.fileno(), 0, 0, int(sys.argv[3])))
PY
    dd if="$TMP/windows.raw" of="$TMP/disk.raw" bs=1M seek=$((START * 512)) oflag=seek_bytes conv=sparse,notrunc status=none
cat >"$NEW/freeldr.ini" <<INI
[FREELOADER]
DefaultOS=Windows
TimeOut=5

[Operating Systems]
Windows="Windows ${SRC#win}"

[Windows]
SystemPath=btrfs($UUID)\\Windows
INI
put_quibble "$TMP/disk.raw@@$((ESP * 512))" "$QUIBBLE" "$NEW/freeldr.ini"

echo "[5/5] Saving it as $(basename "$DST")"
qemu-img convert -c -m 8 -W -o compression_type=zstd -O qcow2 "$TMP/disk.raw" "$NEW/disk.qcow2"
cp "$OVMF_VARS" "$NEW/vars.fd"
cp -r "$BASE/tpm" "$NEW/tpm"
cp "$BASE/os.txt" "$NEW/os.txt"
[ -z "${BUILD:-}" ] || echo "$BUILD" >"$NEW/build"
chmod a-w "$NEW/disk.qcow2" "$NEW/vars.fd"
[ -z "${BUILD:-}" ] || make_room "$NEW_VM"
mv -T "$NEW" "$DST"
echo "Base VM ready: $DST"
echo "Next: tools/lab/vm.sh run $(basename "$DST") tests/boot/job"
