#!/usr/bin/env bash
# Build stick.exe, the program of the USB stick, from Linux.
# Usage: apps/installer/screens/build.sh OUTDIR
# Blood writes LLVM code for Windows. Clang and mingw's import libraries turn it into a program, so
# Microsoft's SDK is not needed. crt.c stands in for the start code of Microsoft's C runtime.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$HERE/../../../tools/lab/env.sh"
OUT="$(realpath -m "${1:?usage: build.sh OUTDIR}")"
CACHE="${CACHE:-$LAB/cache}"
# Blood changes often and breaks code between releases, so the version is fixed.
BLOOD=0.0.25
BLOOD_SHA256=0c5e90877eda2a174500dbe02f37b35b0c5e771a7e60919b3eb42cb517fd7e84

fetch() {
    [ -f "$3" ] || curl -fsSL -o "$3.part" "$1"
    [ -f "$3" ] || mv "$3.part" "$3"
    echo "$2  $3" | sha256sum -c --quiet
}

mkdir -p "$OUT/code" "$CACHE"
fetch "https://github.com/anomalyco/blood/releases/download/v$BLOOD/blood-$BLOOD-linux-x86_64.tar.gz" \
    "$BLOOD_SHA256" "$CACHE/blood-$BLOOD.tar.gz"
if [ ! -x "$CACHE/blood-$BLOOD/blood" ]; then
    mkdir -p "$CACHE/blood-$BLOOD"
    tar -xzf "$CACHE/blood-$BLOOD.tar.gz" -C "$CACHE/blood-$BLOOD"
fi
fetch https://github.com/microsoft/Selawik/releases/download/1.01/Selawik_Release.zip \
    3f62c51e05e3b5a1e6241cf92a371f0be2ea1183aa87b30718bbd40832a8d423 "$CACHE/selawik-1.01.zip"
python3 -I -m zipfile -e "$CACHE/selawik-1.01.zip" "$CACHE/selawik"
cp "$CACHE"/selawik/{selawk,selawksb}.ttf "$OUT/"
mkdir -p "$OUT/licences"
cp "$CACHE/blood-$BLOOD/LICENSE" "$OUT/licences/blood.txt"
cp "$CACHE/blood-$BLOOD/UNICODE-LICENSE.txt" "$OUT/licences/blood-unicode.txt"
cp "$CACHE/blood-$BLOOD/THIRD-PARTY-NOTICES.md" "$OUT/licences/blood-third-party.md"
cp "$ROOT/LICENSES/OFL-selawik.txt" "$ROOT/LICENSES/MIT-fluent-icons.txt" "$OUT/licences/"
cp "$HERE"/src/*.blood "$HERE/crt.c" "$OUT/code/"

docker build -q -t windows-on-btrfs-stick - < "$HERE/Dockerfile" > /dev/null
docker run --rm -i --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e BLOOD_CPU=x86-64 \
    -v "$CACHE/blood-$BLOOD:/blood:ro" -v "$OUT:/out" -w /out/code windows-on-btrfs-stick bash -s <<'IN'
set -euo pipefail
/blood/blood check
/blood/blood build stick.main --target x86_64-pc-windows-msvc --emit-ir -o /tmp/ir > /dev/null
flags="-c -O2 -march=x86-64 -w --target=x86_64-pc-windows-msvc"
ls /tmp/ir/*.ll | xargs -P 4 -I{} sh -c "clang $flags {} -o {}.obj"
clang $flags -ffreestanding crt.c -o /tmp/ir/crt.obj
lib=/usr/x86_64-w64-mingw32/lib
lld-link /nologo /out:/out/stick.exe /subsystem:windows /entry:start /machine:x64 /nodefaultlib \
    /stack:8388608 /opt:ref /tmp/ir/*.obj "$lib"/lib{kernel32,ucrtbase,ntdll,synchronization,bcrypt,ws2_32,gdiplus,user32,gdi32}.a
IN
echo "Built $OUT/stick.exe"
