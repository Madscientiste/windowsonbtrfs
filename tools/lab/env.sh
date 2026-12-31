# shellcheck shell=bash
# Shared by the lab scripts: where the large files live, and where this distro keeps things.
# Source it; don't run it. It sets ROOT, LAB, and the functions below.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

die() { echo "error: $*" >&2; exit 1; }

# After this, a program that stops the script says so. `wob prove` then knows that it was not the driver's fault.
tell_trouble() {
    set -E
    trap 'echo "error: the lab itself failed at: $BASH_COMMAND" >&2' ERR
}

# BUILD becomes a part of folder names.
case "${BUILD:-}" in *[!A-Za-z0-9._-]*) die "BUILD=$BUILD can only have letters, digits, dots, dashes and underscores" ;; esac

# Every worktree shares the main checkout's .lab. A worktree's own path can also be too long:
# Linux refuses a socket path over 107 characters.
if [ -z "${LAB:-}" ]; then
    LAB="$(dirname "$(git -C "$ROOT" rev-parse --path-format=absolute --git-common-dir)")/.lab"
fi

if [ ! -d "$LAB" ]; then
    mkdir -p "$LAB"
    # Only files created after this get copy-on-write off, so it has to come first.
    [ "$(stat -f -c %T "$LAB")" != btrfs ] || chattr +C "$LAB"
fi

# Sets OVMF_CODE and OVMF_VARS, the UEFI firmware without Secure Boot, and OVMF_CODE_SECURE, the one with it.
find_ovmf() {
    local pair
    for pair in \
        /usr/share/edk2/x64/OVMF_CODE.4m.fd:/usr/share/edk2/x64/OVMF_VARS.4m.fd \
        /usr/share/OVMF/OVMF_CODE_4M.fd:/usr/share/OVMF/OVMF_VARS_4M.fd; do
        OVMF_CODE="${pair%%:*}" OVMF_VARS="${pair##*:}"
        # shellcheck disable=SC2034  # for tools/lab/vm.sh
        OVMF_CODE_SECURE="${OVMF_CODE/CODE_4M/CODE_4M.secboot}"
        OVMF_CODE_SECURE="${OVMF_CODE_SECURE/CODE.4m/CODE.secboot.4m}"
        [ ! -f "$OVMF_CODE" ] || [ ! -f "$OVMF_VARS" ] || return 0
    done
    die "no OVMF firmware found (Arch: edk2-ovmf, Ubuntu: ovmf)"
}

# one_at_a_time NAME COMMAND...: two runs may need the same new file. The second one waits here, and COMMAND then finds it.
one_at_a_time() {
    mkdir -p "$LAB/locks"
    (flock 9 && "${@:2}") 9>"$LAB/locks/making-$1"
}

# without_place COMMAND...: use it in ( ), or with & after it. A program in the background can stay when its script is
# gone. It would keep the place of tools/lab/place.py, so this closes all files that the script has open.
without_place() {
    local file
    for file in /proc/self/fd/*; do
        file="${file##*/}"
        [ "$file" -le 2 ] || exec {file}>&-
    done
    exec "$@"
}

# fetch URL SHA256 FILE: downloads FILE once and checks its hash.
fetch() { [ -f "$3" ] || one_at_a_time "$(basename "$3")" download "$@"; }
download() {
    local url="$1" sha="$2" file="$3"
    [ ! -f "$file" ] || return 0
    mkdir -p "$(dirname "$file")"
    curl --fail --silent --show-error --location --proto =https --proto-redir =https -o "$file.part" -- "$url"
    echo "$sha  $file.part" | sha256sum -c --quiet || die "wrong hash for $url"
    mv "$file.part" "$file"
}

# source_at NAME URL TAG COMMIT: puts the source of a library in .lab/cache/NAME, and stops if the tag has moved.
source_at() { [ -d "$LAB/cache/$1" ] || one_at_a_time "$1" clone_source "$@"; }
clone_source() {
    local dir="$LAB/cache/$1"
    [ ! -d "$dir" ] || return 0
    git -c advice.detachedHead=false clone -q --depth 1 --branch "$3" "$2" "$dir.part"
    [ "$(git -C "$dir.part" rev-parse HEAD)" = "$4" ] || die "$1 has moved: $3 is no longer $4"
    mv "$dir.part" "$dir"
}

# Sets MBEDTLS to the source of Mbed TLS, which does the cryptography of the boot loader's signature check.
# 3.6 is its long-term branch.
use_mbedtls() {
    MBEDTLS="$LAB/cache/mbedtls-3.6.8"
    source_at mbedtls-3.6.8 https://github.com/Mbed-TLS/mbedtls v3.6.8 82e69999f91126589a28b70dd75b69fbcabe2711
}

# Puts a btrfs-progs on PATH whose mkfs.btrfs can compress a --rootdir. Ubuntu 22.04 ships
# 5.16, which can't, so the project's own static build is used there.
# It also sets BTRFS to that static build, which runs in tools/lab/linux-vm.sh too.
use_btrfs_progs() {
    local dir="$LAB/tools/btrfs-progs-7.3"
    BTRFS="$dir/btrfs"
    fetch https://github.com/kdave/btrfs-progs/releases/download/v7.3/btrfs.box.static \
        2053f3b4fa67d76d6756a39e0e2bb78bcb5fffdf03a137965d2f206ed5477f01 "$dir/btrfs"
    chmod +x "$dir/btrfs"
    ! mkfs.btrfs --help 2>&1 | grep -q -- --compress || return 0
    ln -sf btrfs "$dir/mkfs.btrfs"
    PATH="$dir:$PATH"
}

unpack_winbtrfs() {
    local dir="$1" zip="$LAB/cache/winbtrfs/btrfs-1.10.zip"
    [ ! -f "$dir/btrfs.inf" ] || return 0
    fetch https://github.com/maharmstone/btrfs/releases/download/v1.10/btrfs-1.10.zip \
        82303494b4fd4c23ad7c6fd69a886cb1a317a0293ee6e283b7c009117133b0c3 "$zip"
    python3 -I -m zipfile -e "$zip" "$dir.part"
    mv "$dir.part" "$dir"
}
# pack_winbtrfs DIR: puts the WinBtrfs driver and its install script in DIR, for a VM job.
pack_winbtrfs() {
    local dir="$1" src="$LAB/cache/winbtrfs/x"
    [ -f "$src/btrfs.inf" ] || one_at_a_time winbtrfs unpack_winbtrfs "$src"
    mkdir -p "$dir"
    cp -r "$src"/btrfs.inf "$src"/btrfs-vol.inf "$src"/btrfs.cat "$src"/amd64 "$ROOT/tests/install-winbtrfs.ps1" "$dir/"
}

# on_btrfs VM: whether this base VM starts from btrfs. Only those have a freeldr.ini.
on_btrfs() { [ -f "$LAB/vms/$1/freeldr.ini" ]; }

# loader_of VM: the folder of its boot loader. A VM of `tools/wob` names it, and another VM has the build of BUILD.
loader_of() { cat "$LAB/vms/$1/loader-dir" 2>/dev/null || echo "$LAB/bootloader${BUILD:+-$BUILD}"; }

# can_replace VM: stops if the base VM exists, except when the same BUILD made it and no other VM is made from it.
can_replace() {
    local dir="$LAB/vms/$1" other
    [ -e "$dir" ] || return 0
    [ -n "${BUILD:-}" ] || die "$1 already exists. Give your build a name with BUILD=NAME, or remove that VM if you made it"
    [ "$(cat "$dir/build" 2>/dev/null)" = "$BUILD" ] || die "$1 already exists, and BUILD=$BUILD did not make it"
    other="$(made_from "$dir/disk.qcow2" "$LAB"/vms/*/disk.qcow2)"
    [ -z "$other" ] || die "$(basename "$(dirname "$other")") is made from $1: remove it first"
}

# made_from DISK OTHER...: prints the first of the other disks that needs DISK.
made_from() {
    local other backing
    for other in "${@:2}"; do
        [ -e "$other" ] || continue
        backing="$(qemu-img info -U --output=json "$other" | jq -r '."full-backing-filename" // empty')" || die "can't read $other"
        [ ! "$backing" -ef "$1" ] || { echo "$other" && return; }
    done
}

# make_room VM: removes the base VM, if can_replace allows it.
make_room() {
    can_replace "$1"
    rm -rf "${LAB:?}/vms/${1:?}"
}

# find_windows DISK.qcow2: sets WIN_NUMBER, WIN_START and WIN_SIZE to the first partition of the type "basic data",
# and ESP_START and ESP_SIZE to the last boot partition in front of it. Another system may have its own before those.
# Without a Windows on the disk, they are empty.
find_windows() {
    local head found
    head="$(mktemp)"
    qemu-img convert -O raw --image-opts \
        "driver=raw,offset=0,size=1048576,file.driver=qcow2,file.file.filename=$1" "$head"
    truncate -s "$(qemu-img info --output=json "$1" | jq '."virtual-size"')" "$head"
    # The copy lacks the backup partition table at the end of the disk, so sfdisk warns.
    found="$(sfdisk --json "$head" 2>/dev/null | jq -r --arg head "$head" '
        .partitiontable.partitions | sort_by(.start)
        | (map(select(.type == "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7"))[0] // empty) as $win
        | (map(select(.type == "C12A7328-F81F-11D2-BA4B-00A0C93EC93B" and .start < $win.start))[-1]) as $esp
        | [($win.node | ltrimstr($head) | ltrimstr("p")), $win.start * 512, $win.size * 512]
          + (if $esp then [$esp.start * 512, $esp.size * 512] else [] end) | map(tostring) | join(" ")')"
    unlink "$head"
    # shellcheck disable=SC2034  # for the scripts that source this
    read -r WIN_NUMBER WIN_START WIN_SIZE ESP_START ESP_SIZE <<<"$found"
}

# boot_log DISK.qcow2: prints the log of our boot loader (docs/boot-log.md). The VM must be off.
boot_log() {
    local esp
    esp="$(mktemp)"
    find_windows "$1"
    qemu-img convert -O raw --image-opts \
        "driver=raw,offset=$ESP_START,size=$ESP_SIZE,file.driver=qcow2,file.file.filename=$1" "$esp"
    mtype -i "$esp" ::/EFI/WindowsOnBtrfs/boot.log || true
    unlink "$esp"
}

# put_quibble ESP DIR INI: installs the Quibble build in DIR on ESP, a FAT partition for mtools.
# Windows makes its own loader the first boot choice again once it can read this partition, and
# that loader can't read btrfs. So Quibble takes its place too, and the original stays beside it.
put_quibble() {
    local esp="$1" build="$2" ini="$3" dir name names=(Boot/bootx64.efi WindowsOnBtrfs/loader.efi) log_dirs=(WindowsOnBtrfs)
    if ! mdir -i "$esp" ::/EFI/WindowsOnBtrfs >/dev/null 2>&1; then
        # Not from our installer: the VM only knows Microsoft's place.
        names=(Boot/bootx64.efi Microsoft/Boot/bootmgfw.efi)
        log_dirs=(Boot Microsoft/Boot) # beside the loader, whichever of the two starts
        mdir -i "$esp" ::/EFI/Microsoft/Boot/bootmgfw-microsoft.efi >/dev/null 2>&1 ||
            mren -i "$esp" ::/EFI/Microsoft/Boot/bootmgfw.efi ::/EFI/Microsoft/Boot/bootmgfw-microsoft.efi
    fi
    for name in "${names[@]}"; do
        dir="::/EFI/$(dirname "$name")"
        mmd -D s -i "$esp" "$dir/drivers" 2>/dev/null || true
        mcopy -o -i "$esp" "$build/quibble.efi" "::/EFI/$name"
        mcopy -o -i "$esp" "$ini" "$dir/freeldr.ini"
        mcopy -o -i "$esp" "$build/btrfs.efi" "$dir/drivers/btrfs.efi"
    done
    [ -f "$build/boot.log" ] || return 0
    # The loader never makes this file, and only uses one of the right size.
    for dir in "${log_dirs[@]}"; do
        name="::/EFI/$dir/boot.log"
        if [ "$({ mtype -i "$esp" "$name" 2>/dev/null || true; } | wc -c)" != 131072 ] && has_room "$esp" 131072; then
            mcopy -o -i "$esp" "$build/boot.log" "$name"
        fi
    done
}

# has_room ESP BYTES: whether a file of this size still leaves 2 MB on ESP, a FAT partition for mtools.
has_room() {
    local free
    free="$(mdir -i "$1" ::/ | sed -n 's/ bytes free$//p' | tr -d ' ')"
    [ $((free - $2)) -ge $((2 << 20)) ]
}

# same_loader UNSIGNED FILE: whether FILE is this loader, signed or not. A signature is at the end, and changes the first KB.
same_loader() { cmp -s -i 1024 -n $(($(stat -c %s "$1") - 1024)) "$1" "$2"; }

# loader_version: what the boot log calls this build. It gets a "+" when a file is changed or DEFINE is set, because two
# different builds can then have the same version. A build with another DRIVER_CERT gets no "+".
# `tools/wob` builds a copy without git: there, the name of the build takes the place of the commit.
loader_version() {
    local version
    version="$(git -C "$ROOT" log -1 --format='%h %cs' 2>/dev/null)" || version="${BUILD:-unknown} $(date +%F)"
    version="${version#wob-}"
    { [ -z "${DEFINE:-}" ] && git -C "$ROOT" diff --quiet HEAD -- system/bootloader 2>/dev/null; } || version="${version/ /+ }"
    echo "$version"
}

# worked ESP LOADER: whether the boot log on ESP has a start of this loader that ended with "handed over to Windows".
# The version in the log is also in the loader's file. A version with "+" or without a commit is no proof.
worked() {
    local version
    while read -r version; do
        ! grep -aqF -- "$version" "$2" || return 0
    done < <(mtype -i "$1" ::/EFI/WindowsOnBtrfs/boot.log 2>/dev/null | awk '
        function finish() {
            if (step == "handed over to Windows" && version ~ /^[0-9a-f]+ /) print version
            version = step = ""
        }
        /^=== start / || /^ *$/ { finish() }
        /^loader: / { version = substr($0, 9) }
        / s  / && sub(/^ +[0-9]+[.][0-9][0-9] s  /, "") { step = $0 }
        END { finish() }' | sort -u)
    return 1
}

# keep_older ESP FILE: FILE becomes the only older loader that the menu can offer (docs/boot-log.md), if there is room.
keep_older() {
    local older=::/EFI/WindowsOnBtrfs/loader-old.efi before
    before="$(mtype -i "$1" "$older" 2>/dev/null | wc -c)" || before=0
    if has_room "$1" $(($(stat -c %s "$2") - before)); then
        mcopy -o -i "$1" "$2" "$older"
    else
        echo "No room to keep the loader from before" >&2
    fi
}

# use_blood CACHE: puts the Blood compiler in $BLOOD_DIR. It changes often and breaks code between releases, so the version is fixed.
use_blood() {
    BLOOD_DIR="$1/blood-0.0.25"
    [ -x "$BLOOD_DIR/blood" ] || one_at_a_time blood unpack_blood "$BLOOD_DIR"
}
unpack_blood() {
    [ ! -x "$1/blood" ] || return 0
    fetch https://github.com/anomalyco/blood/releases/download/v0.0.25/blood-0.0.25-linux-x86_64.tar.gz \
        0c5e90877eda2a174500dbe02f37b35b0c5e771a7e60919b3eb42cb517fd7e84 "$1.tar.gz"
    mkdir -p "$1.part"
    tar -xzf "$1.tar.gz" -C "$1.part"
    mv "$1.part" "$1"
}

# The version of the programs: WOB_VERSION, or the tag of the release that this folder is at. Other builds have none.
use_version() {
    local tag
    [ -n "${WOB_VERSION:-}" ] || ! tag="$(git -C "$ROOT" describe --exact-match --tags --match 'v*' 2>/dev/null)" || export WOB_VERSION="${tag#v}"
}
