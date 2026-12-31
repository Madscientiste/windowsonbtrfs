#!/bin/bash
# Makes the disk of a small Arch with systemd and udisks, in a container of Arch. test.sh calls it once.
set -euo pipefail
day=2026/12/28
echo "Server = https://archive.archlinux.org/repos/$day/\$repo/os/\$arch" >/etc/pacman.d/mirrorlist
root=/tmp/root
mkdir -p "$root/var/lib/pacman"
pacman -Sy --noconfirm --noprogressbar btrfs-progs >/dev/null
pacman -r "$root" -Sy --noconfirm --noprogressbar bash coreutils findutils grep sed gawk procps-ng util-linux systemd \
    btrfs-progs udisks2 tar perl >/dev/null
useradd -R "$root" -m -u 1000 ada
mkdir -p "$root/var/lib/systemd/linger"
touch "$root/var/lib/systemd/linger/ada"
echo lab >"$root/etc/hostname"
# Otherwise systemd turns on everything that is installed, as on the first start of a new computer.
echo 0123456789abcdef0123456789abcdef >"$root/etc/machine-id"
cat >"$root/etc/systemd/system/lab.service" <<U
[Unit]
After=multi-user.target systemd-logind.service udisks2.service user@1000.service
Wants=udisks2.service
[Service]
ExecStart=/bin/sh -c 'mkdir -p /job && tar -xf /dev/vdd -C /job && exec /job/main.sh'
[Install]
WantedBy=graphical.target
U
systemctl --root "$root" -q enable lab.service
touch /out/arch.raw.part
mkfs.btrfs -q --rootdir "$root" --shrink /out/arch.raw.part
truncate -s +512M /out/arch.raw.part
chown "$1" /out/arch.raw.part
mv /out/arch.raw.part /out/arch.raw
