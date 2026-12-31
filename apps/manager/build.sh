#!/usr/bin/env bash
# Builds the window of WoB Manager, wob-manager.exe, from Linux. It needs wob-snapshot.exe beside it.
# Usage: apps/manager/build.sh OUTDIR
# Blood writes LLVM code for Windows, as for the installer's screens. Its ui library also has a part in C.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
OUT="$(realpath -m "${1:?usage: build.sh OUTDIR}")/wob-manager.exe"
CACHE="${CACHE:-$LAB/cache}"
use_blood "$CACHE"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$CACHE/blood-home" "$CACHE/blood-ui-c"
# Blood stops when two of them make the same cache.
exec 9>"$CACHE/blood-home/lock"
flock 9
cp "$HERE"/*.blood "$HERE"/{package.lock,app.manifest,icon.ico} "$HERE/../installer/screens/crt.c" "$HERE/load.c" "$WORK/"

# package.lock has the hash of each library, so a changed one stops the build.
HOME="$CACHE/blood-home" bash -c 'cd "$1" && "$2/blood" pkg fetch' - "$WORK" "$BLOOD_DIR" >/dev/null
UI="$(grep -A9 'name: "ui"' "$HERE/package.lock" | sed -n 's/.*"blake3:\(.*\)"/\1/p')"

docker build -q -t lab-installer - <"$HERE/../installer/Dockerfile" >/dev/null
# Windows shows the first icon in the program, in the Start menu and on the taskbar.
echo '1 ICON "icon.ico"' | docker run --rm -i --network none -u "$(id -u):$(id -g)" -v "$WORK:/work" -w /work lab-installer \
    x86_64-w64-mingw32-windres -O res -o icon.res
docker build -q -t windows-on-btrfs-stick - <"$HERE/../installer/screens/Dockerfile" >/dev/null
docker run --rm -i --network none -u "$(id -u):$(id -g)" -e HOME=/home -e BLOOD_CPU=x86-64 -e BLOOD_OFFLINE=1 -e UI="$UI" \
    -v "$BLOOD_DIR:/blood:ro" -v "$CACHE/blood-home:/home" -v "$CACHE/blood-ui-c:/c" -v "$WORK:/work" -w /work windows-on-btrfs-stick bash -s <<'IN'
set -euo pipefail
/blood/blood test >/dev/null
/blood/blood build manager.main --target x86_64-pc-windows-msvc --emit-ir -o /tmp/ir >/dev/null
flags="-c -O2 -march=x86-64 -w"
msvc="$flags --target=x86_64-pc-windows-msvc"
# mingw's headers don't go with the msvc target.
mingw="$flags --target=x86_64-w64-windows-gnu -fms-extensions -std=c23 -isystem /usr/x86_64-w64-mingw32/include
    -D_UCRT -DWIN32_LEAN_AND_MEAN -DNOMINMAX -DUNICODE -D_UNICODE -DCOBJMACROS -I. -Iwin -Imac"
for file in crt load; do clang $msvc -ffreestanding $file.c -o /tmp/ir/$file.obj; done
for file in /tmp/ir/*.ll; do echo "clang $msvc $file -o $file.obj"; done | xargs -P 8 -d '\n' -I{} sh -c '{}'
# The C part is always the same for one version of the library, so it is built once.
if [ ! -d "/c/$UI" ]; then
    mkdir /tmp/c
    cd "/home/.cache/blood/v1/pkgs/$UI"
    for file in linux/wayland_stubs win/{d3d12,text,shell,uia}_win; do
        echo "clang $(echo $mingw) $file.c -o /tmp/c/$(basename "$file").obj"
    done | xargs -P 8 -d '\n' -I{} sh -c '{}'
    cd /work
    cp -r /tmp/c "/c/$UI.part$HOSTNAME" && mv -T "/c/$UI.part$HOSTNAME" "/c/$UI"
fi
lib=/usr/x86_64-w64-mingw32/lib
lld-link /nologo /out:/work/app.exe /subsystem:windows /entry:start /machine:x64 /nodefaultlib /stack:8388608 /opt:ref \
    /alternatename:___chkstk_ms=__chkstk /manifest:embed /manifestuac:no /manifestinput:app.manifest icon.res /tmp/ir/*.obj "/c/$UI"/*.obj \
    "$lib"/lib{kernel32,ucrtbase,ntdll,synchronization,bcrypt,ws2_32,d3d12,dxgi,dwrite,dcomp,dwmapi,imm32,ole32,oleaut32,dxguid,user32,gdi32,advapi32,uuid,mingwex}.a
IN
mkdir -p "$(dirname "$OUT")"
cp "$WORK/app.exe" "$OUT"
echo "Built $OUT"
