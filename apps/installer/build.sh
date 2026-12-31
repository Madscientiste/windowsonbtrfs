#!/usr/bin/env bash
# Make the USB stick that installs Windows on btrfs, as a disk image.
# Usage: apps/installer/build.sh [ISO]     (needs system/driver/build.sh and system/bootloader/build.sh first)
#   ISO: a Windows install disc, .lab/iso/win11.iso by default
# The stick's wob folder may also hold unattend.xml, extra/ (copied to the new C:), and start.cmd (what the stick runs),
# and policy/ (made by system/driver/policy/make.sh, for a PC with Secure Boot on).
# BUILD=NAME takes the driver and the loader that were built with the same BUILD.
# Output: .lab/installer/stick.img, for a stick of its own, and .lab/installer/windows-on-btrfs.iso, for a Ventoy stick
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
ISO="$(realpath "${1:-$LAB/iso/win11.iso}")"
OUT="$LAB/installer"
CACHE="$LAB/cache/installer"
DRIVER="$LAB/winbtrfs${BUILD:+-$BUILD}/btrfs.sys"
LOADER="$LAB/bootloader${BUILD:+-$BUILD}"
[ -f "$DRIVER" ] || die "run system/driver/build.sh first"
[ -f "$LOADER/boot.log" ] || die "run system/bootloader/build.sh first"
mkdir -p "$OUT" "$CACHE/cargo"
WORK="$(mktemp -d -p "$OUT" build.XXXX)"
trap 'rm -rf "$WORK"' EXIT

echo "[1/4] Building the installer"
docker build -q -t lab-installer - <"$ROOT/apps/installer/Dockerfile" >/dev/null
in_docker() { docker run --rm -i --cpus 8 --memory 6g --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo \
    -v "$CACHE/cargo:/cargo" -v "$ROOT:/repo" -v "$WORK:/work" -w /repo lab-installer "$@"; }
in_docker cargo build --quiet --release --locked -p wob-install --target x86_64-pc-windows-gnu

echo "[2/4] Unpacking the Windows disc"
disc="$WORK/disc"
mkdir "$disc"
xorriso -osirrox on -indev "$ISO" -extract / "$disc" 2>/dev/null
chmod -R u+w "$disc"
# Image 1 is the bare small Windows. Image 2 has Microsoft's own installer on top.
wimlib-imagex export "$disc/sources/boot.wim" 1 "$WORK/boot.wim" --boot >/dev/null

echo "[3/4] Preparing the small Windows"
sed 's/$/\r/' "$ROOT/apps/installer/start.cmd" >"$WORK/startnet.cmd"
echo "add $WORK/startnet.cmd /Windows/System32/startnet.cmd" | wimlib-imagex update "$WORK/boot.wim" 1 >/dev/null
# Our driver has a test signature, so the small Windows has to start in test mode.
cp "$disc/efi/microsoft/boot/bcd" "$WORK/bcd"
in_docker hivexregedit --merge /work/bcd <<'REG'
Windows Registry Editor Version 5.00

[\Objects\{7619dcc9-fafe-11d9-b411-000476eba25f}\Elements\16000049]
"Element"=hex:01
REG

echo "[4/4] Writing the stick"
wob="$WORK/wob"
mkdir -p "$wob/driver" "$wob/system32" "$wob/loader"
"$ROOT/apps/manager/build-all.sh" "$wob/programs"
pack_winbtrfs "$WORK/winbtrfs"
cp "$WORK"/winbtrfs/amd64/{mkbtrfs.exe,ubtrfs.dll,shellbtrfs.dll} "$wob/system32/"
cp "$DRIVER" "$wob/driver/"
cp "$LOADER"/{quibble.efi,btrfs.efi,boot.log} "$wob/loader/"
cp "$ROOT/target/x86_64-pc-windows-gnu/release/wob-install.exe" "$wob/"
"$ROOT/apps/installer/licences.sh" "$wob/licences"
# Real sizes: a compressed or shared file takes less room here than on the stick.
mv "$WORK/boot.wim" "$disc/sources/boot.wim"
cp "$WORK/bcd" "$disc/efi/microsoft/boot/bcd"
size=$(($(du -scm --apparent-size "$disc" "$wob" | tail -1 | cut -f1) + 200))
stick="$WORK/stick.img"
truncate -s "${size}M" "$stick"
# Like Microsoft's sticks. Windows gives no drive letter to an EFI system partition.
printf 'label: dos\nstart=2048, type=c, bootable\n' | sfdisk -q "$stick"
fat="$stick@@1M"
mformat -i "$fat" -F -v WOBSTICK -T "$(((size - 2) * 2048))" ::
mcopy -s -i "$fat" "$disc/efi" "$disc/boot" "$wob" ::/
mmd -i "$fat" ::/sources
mcopy -i "$fat" "$disc"/sources/boot.wim "$disc"/sources/install*.* ::/sources/
mv "$stick" "$OUT/stick.img"
mv "$wob" "$disc/"
# Only for UEFI, and without "Press any key to boot from CD". Ventoy starts it only with -udf, as Microsoft's own.
genisoimage -quiet -udf -iso-level 3 -allow-limited-size -J -joliet-long -V WOBSTICK -o "$WORK/stick.iso" \
    -e efi/microsoft/boot/efisys_noprompt.bin -no-emul-boot "$disc"
mv "$WORK/stick.iso" "$OUT/windows-on-btrfs.iso"
echo "Built $OUT/stick.img. Copy it to a USB stick, or start a VM from it."
echo "Built $OUT/windows-on-btrfs.iso. Copy it as a file to a Ventoy stick."
