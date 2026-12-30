#!/usr/bin/env bash
# Checks what tools/lab/update-bootloader.sh leaves on a boot partition. The loaders are made-up files, and nothing starts.
# Usage: tests/older-loader/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2 && exit 1; }

export LAB="$TMP/lab"
mkdir -p "$TMP/root/tools/lab" "$LAB/vms/vm"
cp "$HERE"/../../tools/lab/{env,update-bootloader}.sh "$TMP/root/tools/lab/"
# Like the real one, it changes the header and adds something at the end.
cat >"$TMP/root/tools/lab/sign-efi.sh" <<'SH'
#!/usr/bin/env bash
mkdir -p "$2"
cp "$1"/* "$2/"
[ -f "$1/btrfs.efi" ]
printf 'signed' | dd of="$2/quibble.efi" bs=1 seek=512 conv=notrunc status=none
tail -c 9 "$2/quibble.efi" | grep -q SIGNATURE || printf 'SIGNATURE' >>"$2/quibble.efi"
SH
chmod +x "$TMP/root/tools/lab/sign-efi.sh"
echo 'SystemPath=x' >"$LAB/vms/vm/freeldr.ini"
truncate -s 80M "$TMP/disk.raw"
sfdisk -q "$TMP/disk.raw" <<'END'
label: gpt
start=2048, size=102400, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B
size=40960, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7
END
mkfs.fat -F 32 -S 512 --offset 2048 "$TMP/disk.raw" 51200 >/dev/null 2>&1
esp="$TMP/disk.raw@@1M"
mmd -i "$esp" ::/EFI ::/EFI/Boot ::/EFI/WindowsOnBtrfs

build() { # build NAME: a loader of 2 MB that only holds its name
    mkdir -p "$LAB/bootloader-$1"
    yes "$1" 2>/dev/null | head -c 2097152 >"$LAB/bootloader-$1/quibble.efi" || true
    echo reader >"$LAB/bootloader-$1/btrfs.efi"
    head -c 131072 /dev/zero | tr '\0' ' ' >"$LAB/bootloader-$1/boot.log"
}
update() { # update NAME: puts it in the VM, then copies the partition's files to $TMP/now
    qemu-img convert -O qcow2 "$TMP/disk.raw" "$LAB/vms/vm/disk.qcow2"
    BUILD="$1" "$TMP/root/tools/lab/update-bootloader.sh" vm >"$TMP/log" 2>&1 || fail "the update to $1 stopped: $(cat "$TMP/log")"
    qemu-img convert -O raw "$LAB/vms/vm/disk.qcow2" "$TMP/disk.raw"
    rm -rf "$TMP/now" "$LAB/vms/vm/disk.qcow2"
    mkdir "$TMP/now"
    mcopy -i "$esp" "::/EFI/WindowsOnBtrfs/*.*" "$TMP/now/"
}
holds() { # holds LOADER OLDER: which two loaders there are, or "none"
    [ "$(tail -c +1025 "$TMP/now/loader.efi" | head -n 2 | tail -n 1)" = "$1" ] || fail "the loader is not $1"
    if [ "$2" = none ]; then
        [ "$(ls "$TMP/now")" = $'boot.log\nfreeldr.ini\nloader.efi' ] || fail "an older loader came from nowhere"
    else
        [ "$(tail -c +1025 "$TMP/now/loader-old.efi" | head -n 2 | tail -n 1)" = "$2" ] || fail "the older loader is not $2"
        [ "$(find "$TMP/now" -name '*.efi' | wc -l)" = 2 ] || fail "there is more than one older loader"
    fi
}

for name in first second third fourth fifth; do build "$name"; done
update first
holds first none
[ "$(wc -c <"$TMP/now/boot.log")" = 131072 ] || fail "there is no empty boot log"
echo "a log of this computer" | mcopy -o -i "$esp" - ::/EFI/WindowsOnBtrfs/boot.log
update second
holds second first
grep -q 'of this computer' "$TMP/now/boot.log" || fail "the update replaced a boot log that was in use"
update second
holds second first
update third
holds third second

echo keys >"$LAB/vms/vm/secure-boot"
update third
holds third second
update fourth
holds fourth third
for file in loader loader-old; do
    [ "$(tail -c 9 "$TMP/now/$file.efi")" = SIGNATURE ] || fail "with Secure Boot, $file.efi has no signature"
done
update fourth
holds fourth third

mdel -i "$esp" ::/EFI/WindowsOnBtrfs/loader-old.efi ::/EFI/WindowsOnBtrfs/boot.log
free="$(mdir -i "$esp" ::/ | sed -n 's/ bytes free$//p' | tr -d ' ')"
head -c $((free - 2097152)) /dev/zero | mcopy -i "$esp" - ::/full
update fifth
[ "$(ls "$TMP/now")" = $'freeldr.ini\nloader.efi' ] || fail "a full partition got more than the new loader"
grep -q 'No room to keep' "$TMP/log" || fail "the update did not say that there is no older loader"
echo "PASS: one older loader at most, and only when there is room"
