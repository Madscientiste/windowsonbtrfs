#!/usr/bin/env bash
# Make the USB stick that installs Windows on btrfs, as a disk image.
# Usage: installer/build.sh [ISO]     (needs driver/build.sh and bootloader/build.sh pr144 first)
#   ISO: a Windows install disc, .lab/iso/win11.iso by default
# The stick's wob folder may also hold unattend.xml, extra/ (copied to the new C:), and start.cmd (what the stick runs).
# Output: .lab/installer/stick.img
set -euo pipefail
. "$(dirname "$0")/../lab/env.sh"
ISO="$(realpath "${1:-$LAB/iso/win11.iso}")"
OUT="$LAB/installer"
CACHE="$LAB/cache/installer"
DRIVER="$LAB/winbtrfs/btrfs.sys"
LOADER="$LAB/quibble/pr144"
[ -f "$DRIVER" ] || die "run driver/build.sh first"
[ -f "$LOADER/quibble.efi" ] || die "run bootloader/build.sh pr144 first"
mkdir -p "$OUT" "$CACHE/cargo"
WORK="$(mktemp -d -p "$OUT" build.XXXX)"
trap 'rm -rf "$WORK"' EXIT

echo "[1/4] Building the installer"
docker build -q -t lab-installer - <"$ROOT/installer/Dockerfile" >/dev/null
in_docker() { docker run --rm -i --cpus 8 --memory 6g --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo \
    -v "$CACHE/cargo:/cargo" -v "$ROOT:/repo" -v "$WORK:/work" -w /repo lab-installer "$@"; }
in_docker cargo build --quiet --release --locked -p wob-install --target x86_64-pc-windows-gnu

echo "[2/4] Unpacking the Windows disc"
disc="$CACHE/$(basename "$ISO" .iso)-$(stat -c %Y "$ISO")"
if [ ! -d "$disc" ]; then
    mkdir -p "$disc.part"
    xorriso -osirrox on -indev "$ISO" -extract / "$disc.part" 2>/dev/null
    chmod -R u+w "$disc.part"
    # Image 1 is the bare small Windows. Image 2 has Microsoft's own installer on top.
    wimlib-imagex export "$disc.part/sources/boot.wim" 1 "$disc.part/small.wim" --boot >/dev/null
    mv "$disc.part" "$disc"
fi

echo "[3/4] Preparing the small Windows"
cp --reflink=auto "$disc/small.wim" "$WORK/boot.wim"
sed 's/$/\r/' "$ROOT/installer/start.cmd" >"$WORK/startnet.cmd"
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
pack_winbtrfs "$WORK/winbtrfs"
cp "$WORK"/winbtrfs/amd64/{mkbtrfs.exe,ubtrfs.dll,shellbtrfs.dll} "$wob/system32/"
cp "$DRIVER" "$wob/driver/"
cp "$LOADER"/{quibble,btrfs}.efi "$wob/loader/"
cp "$ROOT/target/x86_64-pc-windows-gnu/release/wob-install.exe" "$wob/"
size=$(($(du -sm "$disc" | cut -f1) - $(du -cm "$disc/sources/boot.wim" | tail -1 | cut -f1) + 400))
stick="$WORK/stick.img"
truncate -s "${size}M" "$stick"
# Like Microsoft's sticks. Windows gives no drive letter to an EFI system partition.
printf 'label: dos\nstart=2048, type=c, bootable\n' | sfdisk -q "$stick"
fat="$stick@@1M"
mformat -i "$fat" -F -v WOBSTICK -T "$(((size - 2) * 2048))" ::
mcopy -s -i "$fat" "$disc/efi" "$disc/boot" "$wob" ::/
mmd -i "$fat" ::/sources
mcopy -i "$fat" "$WORK/boot.wim" "$disc"/sources/install*.* ::/sources/
mcopy -o -i "$fat" "$WORK/bcd" ::/efi/microsoft/boot/bcd
mv "$stick" "$OUT/stick.img"
echo "Built $OUT/stick.img. Copy it to a USB stick, or start a VM from it."
