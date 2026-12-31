#!/usr/bin/env bash
# Checks what tools/lab/update-bootloader.sh leaves on a boot partition. The loaders are made-up files, and nothing starts.
# The blocks of the boot log in logs/ are from real starts in a VM.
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

version() { # as in the file of a real loader. All test builds have the same one, with "+".
    case "$1" in test*) echo "1234567+ 2026-12-30" ;; *) echo "$(sha1sum <<<"$1" | cut -c 1-7) 2026-12-30" ;; esac
}
# build NAME: a loader of 2 MB that only holds its name and its version
build() {
    mkdir -p "$LAB/bootloader-$1"
    { yes "$1" 2>/dev/null || true; } | head -c 2097000 >"$LAB/bootloader-$1/quibble.efi"
    printf '%152s' "$(version "$1")" >>"$LAB/bootloader-$1/quibble.efi"
    echo reader >"$LAB/bootloader-$1/btrfs.efi"
    for _ in {1..64}; do printf '%2047s\n' ''; done >"$LAB/bootloader-$1/boot.log"
}
folder=WindowsOnBtrfs
update() { # update NAME: puts it in the VM, then copies the files of the loader's folder to $TMP/now
    qemu-img convert -O qcow2 "$TMP/disk.raw" "$LAB/vms/vm/disk.qcow2"
    BUILD="$1" "$TMP/root/tools/lab/update-bootloader.sh" vm >"$TMP/log" 2>&1 || fail "the update to $1 stopped: $(cat "$TMP/log")"
    qemu-img convert -O raw "$LAB/vms/vm/disk.qcow2" "$TMP/disk.raw"
    rm -rf "$TMP/now" "$LAB/vms/vm/disk.qcow2"
    mkdir "$TMP/now"
    mcopy -i "$esp" "::/EFI/$folder/*.*" "$TMP/now/"
}
start=0
logged() { # logged NAME HOW: the next start in the boot log is one of this loader, as in logs/HOW.txt
    local text
    start=$((start + 1))
    text="=== start $start ===
$(sed "s/^loader: .*/loader: $(version "$1")/" "$HERE/logs/$2.txt")"
    mcopy -n -i "$esp" ::/EFI/WindowsOnBtrfs/boot.log "$TMP/boot.log"
    printf '%s\n%*s\n' "$text" $((2046 - ${#text})) '' |
        dd of="$TMP/boot.log" bs=2048 seek=$((start % 64)) conv=notrunc status=none
    mcopy -o -i "$esp" "$TMP/boot.log" ::/EFI/WindowsOnBtrfs/boot.log
    rm "$TMP/boot.log"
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

for name in first second third fourth fifth sixth test1 test2; do build "$name"; done
update first
holds first none
[ "$(wc -c <"$TMP/now/boot.log")" = 131072 ] || fail "there is no empty boot log"
update second
holds second none
update first
logged first worked
update second
holds second first
grep -q '^=== start 1 ===$' "$TMP/now/boot.log" || fail "the update replaced a boot log that was in use"
update second
holds second first
logged second froze
update third
holds third first
logged third came-back
update fourth
holds fourth first
grep -q 'has no good start' "$TMP/log" || fail "the update did not say why the older loader stayed"
update second
logged second worked
logged second froze
update third
holds third second
logged third worked

log=::/EFI/WindowsOnBtrfs/boot.log
head -c 65536 /dev/zero | mcopy -o -i "$esp" - "$log"
update third
cmp -s "$TMP/now/boot.log" "$LAB/bootloader-third/boot.log" || fail "a boot log of the wrong size stayed"
logged third worked

echo keys >"$LAB/vms/vm/secure-boot"
[ "$(tail -c 9 "$TMP/now/loader.efi")" != SIGNATURE ] || fail "the loader has a signature before Secure Boot is on"
update fourth
holds fourth third
for file in loader loader-old; do
    [ "$(tail -c 9 "$TMP/now/$file.efi")" = SIGNATURE ] || fail "with Secure Boot, $file.efi has no signature"
done
update fourth
holds fourth third
logged fourth worked

update test1
holds test1 fourth
logged test1 worked
update test2
holds test2 fourth
logged test2 froze
update fourth

mdel -i "$esp" ::/EFI/WindowsOnBtrfs/loader-old.efi
free="$(mdir -i "$esp" ::/ | sed -n 's/ bytes free$//p' | tr -d ' ')"
head -c $((free - 2097152)) /dev/zero | mcopy -i "$esp" - ::/full
update fifth
holds fifth none
grep -q 'No room to keep' "$TMP/log" || fail "the update did not say that there is no older loader"
mdel -i "$esp" ::/EFI/WindowsOnBtrfs/boot.log
head -c 131072 /dev/zero | mcopy -i "$esp" - ::/more
update sixth
[ "$(ls "$TMP/now")" = $'freeldr.ini\nloader.efi' ] || fail "a full partition got more than the new loader"

# A computer without our installer: the loader takes Microsoft's place, and its log is beside it.
mkfs.fat -F 32 -S 512 --offset 2048 "$TMP/disk.raw" 51200 >/dev/null 2>&1
mmd -i "$esp" ::/EFI ::/EFI/Boot ::/EFI/Microsoft ::/EFI/Microsoft/Boot
echo microsoft | mcopy -i "$esp" - ::/EFI/Microsoft/Boot/bootmgfw.efi
for folder in Boot Microsoft/Boot; do
    update first
    cmp -s "$TMP/now/boot.log" "$LAB/bootloader-first/boot.log" || fail "there is no empty boot log in EFI/$folder"
done

# The version that build.sh gives a loader.
root="$TMP/root"
mkdir -p "$root/system/bootloader"
echo code >"$root/system/bootloader/main.cpp"
git -C "$root" init -q
git -C "$root" add system tools
git -C "$root" -c user.name=test -c user.email=test@example.org commit -qm test
built() { DEFINE="$1" bash -c '. "$0/tools/lab/env.sh"; loader_version' "$root"; }
commit="$(git -C "$root" log -1 --format=%h)"
[[ "$(built '')" == "$commit "* ]] || fail "a clean build has the version $(built '')"
[[ "$(built TEST_FREEZE=20)" == "$commit+ "* ]] || fail "a test build has the version of a normal one"
echo more >>"$root/system/bootloader/main.cpp"
[[ "$(built '')" == "$commit+ "* ]] || fail "a build with changed files has the version of a clean one"
mv "$root/.git" "$TMP/git"
[[ "$(BUILD=wob-1234abcd built '')" =~ ^1234abcd\+\ [0-9]{4}-[0-9]{2}-[0-9]{2}$ ]] ||
    fail "a build of wob has the version $(BUILD=wob-1234abcd built '')"
echo "PASS: one older loader at most, one that worked, and only when there is room"
