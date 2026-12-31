#!/usr/bin/env bash
# For the tests that sign a boot loader. Source it after tools/lab/env.sh and use_btrfs_progs.

key() { uv run --quiet --no-project --with cryptography==47.0.0 python -I "$ROOT/tests/loader-update/key.py" "$1"; }

# pc_with_key VM NEW RUN: makes the VM NEW on top of VM, and RUN/linux.img, the Linux disk with its keys as sbctl keeps them.
# The firmware of NEW also trusts the key "db", and belongs to the key "PK".
pc_with_key() {
    local from="$LAB/vms/$1" to="$LAB/vms/$2" linux="$3/linux" keys="$3/linux/root/var/lib/sbctl/keys"
    [ -e "$from/secure-boot" ] || die "$1 has Secure Boot off"
    key "$linux/old/db" # one that the firmware doesn't trust
    key "$keys/db"
    key "$keys/PK"
    mkdir "$linux/root/db"
    echo "of another program" >"$linux/root/db/db.pem" # it is looked at first
    truncate -s 300M "$linux.img"
    mkfs.btrfs -q --rootdir "$linux" "$linux.img" >/dev/null
    cp -R "$from/"{tpm,freeldr.ini,os.txt,secure-boot} "$to/"
    qemu-img create -q -f qcow2 -b "$from/disk.qcow2" -F qcow2 "$to/disk.qcow2"
    uvx --quiet --from virt-firmware==26.12.1 virt-fw-vars -i "$from/vars.fd" -o "$to/vars.fd" \
        --add-db "$(uuidgen)" "$keys/db/db.pem" --set-pk "$(uuidgen)" "$keys/PK/PK.pem" 2>/dev/null
}

# The build of a boot loader, as the loader says it.
loader_version() { grep -aoE '[0-9a-f]{7,}[+]? 20[0-9]{2}-[0-9]{2}-[0-9]{2}' "$1" | head -n 1; }
