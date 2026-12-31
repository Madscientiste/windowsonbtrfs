#!/usr/bin/env bash
# Builds the one file that puts WoB Manager on a Windows on btrfs. All its programs and licences are inside.
# Usage: apps/setup/build.sh [OUT.exe]          (.lab/manager/WoB-Manager-Setup.exe by default)
#        apps/setup/build.sh OUT.exe FOLDER     the same, with programs that apps/manager/build-all.sh made before
#        apps/setup/build.sh OUT.exe --empty    the copy that stays on the PC, to remove WoB Manager
# It links with LLVM's linker, because GNU's leaves _load_config_used out.
# WOB_VERSION=1.2.3 gives it that version. A build on the tag of a release takes the version from there.
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
OUT="$(realpath -m "${1:-$LAB/manager/WoB-Manager-Setup.exe}")"
CACHE="$LAB/cache/installer"
mkdir -p "$CACHE/cargo" "$(dirname "$OUT")"
use_version
programs=()
if [ "${2:-}" != --empty ]; then
    from="${2:-}"
    if [ -z "$from" ]; then
        TMP="$(mktemp -d)"
        trap 'rm -rf "$TMP"' EXIT
        from="$TMP/programs"
        "$ROOT/apps/manager/build-all.sh" "$from"
    fi
    programs=(-v "$(realpath "$from"):/programs:ro" -e WOB_PROGRAMS=/programs)
fi
docker build -q -t lab-installer - <"$ROOT/apps/installer/Dockerfile" >/dev/null
docker run --rm -i --cpus 8 --memory 6g --user "$(id -u):$(id -g)" -e CARGO_HOME=/cargo -e WOB_VERSION "${programs[@]}" \
    -v "$CACHE/cargo:/cargo" -v "$ROOT:/repo" -w /repo/apps/setup lab-installer bash -s <<'IN'
set -euo pipefail
gcc="$(dirname "$(x86_64-w64-mingw32-gcc -print-libgcc-file-name)")"
x86_64-w64-mingw32-windres setup.rc /tmp/setup.o
cargo rustc --quiet --release --locked --target x86_64-pc-windows-gnu -- -C link-arg=/tmp/setup.o \
    -C linker=rust-lld -C linker-flavor=ld.lld -C link-self-contained=yes -L /usr/x86_64-w64-mingw32/lib -L "$gcc"
IN
cp "$ROOT/target/x86_64-pc-windows-gnu/release/wob-setup.exe" "$OUT"
grep -q ' 00000140 Load Configuration' <<<"$(objdump -p "$OUT")" ||
    die "$OUT would load a library from the folder of downloads: see src/windows.rs"
echo "Built $OUT"
