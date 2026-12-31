#!/usr/bin/env bash
# Checks which VM tools/lab/update-driver.sh makes or replaces. A small stand-in takes the place of Windows.
# Usage: tests/lab-builds/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

mkdir -p "$TMP/root/tools/lab" "$TMP/lab/vms/base/tpm"
cp "$HERE"/../../tools/lab/{env,update-driver,swap-driver}.sh "$HERE/../../tools/lab/loaded-driver.cs" "$TMP/root/tools/lab/"
cp -r "$HERE/../../tools/lab/answer" "$TMP/root/tools/lab/"
cat >"$TMP/root/tools/lab/vm.sh" <<'SH'
#!/usr/bin/env bash
mkdir -p "$RUN_DIR/out" "$RUN_DIR/tpm"
echo exit-ok >"$RUN_DIR/out/status.txt"
qemu-img create -q -f qcow2 -b "$LAB/vms/$2/disk.qcow2" -F qcow2 "$RUN_DIR/disk.qcow2"
cp "$3/btrfs.sys" "$RUN_DIR/vars.fd" # shows which driver the VM got
# Another run that is faster, for the test of two runs at once.
[ -z "${FASTER:-}" ] || { mkdir -p "$LAB/vms/$FASTER"; echo theirs >"$LAB/vms/$FASTER/vars.fd"; }
[ ! -e "$LAB/break-windows" ]
SH
cat >"$TMP/root/tools/lab/update-bootloader.sh" <<'SH'
#!/usr/bin/env bash
echo written >>"$LAB/loaders"
[ ! -e "$LAB/break-loader" ]
SH
cat >"$TMP/root/tools/lab/linux-vm.sh" <<'SH'
#!/usr/bin/env bash
echo "WRITTEN $({ cat "$FILE"; echo -n "${DAMAGE:-}"; } | sha256sum)"
SH
chmod +x "$TMP"/root/tools/lab/*.sh
export LAB="$TMP/lab"
qemu-img create -q -f qcow2 "$LAB/vms/base/disk.qcow2" 1M
echo 'SystemPath=x' >"$LAB/vms/base/freeldr.ini"
echo 'OsName: Windows' >"$LAB/vms/base/os.txt"
build() { # build SUFFIX TEXT
    mkdir -p "$LAB/winbtrfs$1" "$LAB/bootloader$1"
    echo "$2" >"$LAB/winbtrfs$1/btrfs.sys"
    echo loader | tee "$LAB/bootloader$1/quibble.efi" >"$LAB/bootloader$1/btrfs.efi"
}
update() { "$TMP/root/tools/lab/update-driver.sh" base >"$TMP/log" 2>&1; }
holds() { [ "$(cat "$LAB/vms/$1/vars.fd")" = "$2" ] || fail "$1 does not hold the driver '$2'"; }

build "" shared
build -one first
build -two second
update || fail "no VM without a name: $(cat "$TMP/log")"
BUILD=one update || fail "no VM for a build with a name: $(cat "$TMP/log")"
BUILD=two update || fail "no VM for a second build: $(cat "$TMP/log")"
holds base-patched shared
holds base-one first
holds base-two second

build -one changed
BUILD=one update || fail "a second run did not replace its own VM: $(cat "$TMP/log")"
holds base-one changed
! update || fail "a build without a name replaced a VM"
build -patched other
! BUILD=patched update || fail "a build replaced a VM that it did not make"
holds base-patched shared

mkdir "$LAB/vms/top"
qemu-img create -q -f qcow2 -b "$LAB/vms/base-one/disk.qcow2" -F qcow2 "$LAB/vms/top/disk.qcow2"
! BUILD=one update || fail "it replaced a VM that another VM needs"
grep -q "top is made from base-one" "$TMP/log" || fail "it did not name the VM in the way"
holds base-one changed

ln -s "$LAB" "$TMP/link"
! LAB="$TMP/link" BUILD=one update || fail "it missed the VM on top, with another path to the lab"
grep -q "top is made from base-one" "$TMP/log" || fail "it stopped for another reason"

build -four fourth
! FASTER=base-four BUILD=four update || fail "it took a VM that another run had just made"
holds base-four theirs
touch "$LAB/break-windows"
! BUILD=two update || fail "it worked although Windows failed"
holds base-two second
rm "$LAB/break-windows"
! BUILD=a/b update || fail "it took a name with a slash"
grep -q "can only have" "$TMP/log" || fail "it did not say what is wrong with the name"

rm "$LAB/bootloader-two/quibble.efi"
! BUILD=two update || fail "it worked without a boot loader"
holds base-two second
build -three third
swap() {
    BUILD="$1" DRIVER_DIR="$LAB/winbtrfs-$1" LOADER_DIR="$LAB/bootloader-$1" \
        "$TMP/root/tools/lab/swap-driver.sh" base-ready "base-$1" >"$TMP/log" 2>&1
}
loaders() { [ "$(wc -l <"$LAB/loaders")" = "$1" ] || fail "$2"; }
build -ready first
build -five fifth
BUILD=ready DRIVER_NAME=btrfs-swap.sys update || fail "no prepared VM: $(cat "$TMP/log")"
! swap ready || fail "it put a VM on top of itself"
: >"$LAB/loaders"
swap five || fail "no VM with a swapped driver: $(cat "$TMP/log")"
loaders 0 "it wrote the same boot loader again"
echo new >"$LAB/bootloader-five/btrfs.efi"
swap five || fail "a second swap did not replace its own VM: $(cat "$TMP/log")"
loaders 1 "it kept the old boot loader"
# shellcheck source=/dev/null
loader_of() { (. "$TMP/root/tools/lab/env.sh" && loader_of "$1"); }
[ "$(loader_of base-five) $(loader_of base)" = "$LAB/bootloader-five $LAB/bootloader" ] ||
    fail "a test would take another boot loader than the one of its VM"
build -six sixth
! DAMAGE=x swap six || fail "it took a disk with another driver on it"
[ ! -e "$LAB/vms/base-six" ] || fail "it left a VM with another driver"
touch "$LAB/break-loader"
! BUILD=three update || fail "it worked although the boot loader was not installed"
[ ! -e "$LAB/vms/base-three" ] || fail "it left an unfinished VM"
rm -rf "$LAB/vms/top"
build -one again
! BUILD=one update || fail "it worked although the boot loader was not installed"
holds base-one changed
echo "PASS: each build has its own VM"
