#!/usr/bin/env bash
# Checks a data-drive run from Linux and writes RUN/report.md.
# Usage: lab/tests/data-drive/verify.sh RUN_DIR
set -uo pipefail

. "$(dirname "$0")/../../env.sh"
use_btrfs_progs
RUN="${1:?run dir}"
IMG="$RUN/btrfs.img"
OUT="$RUN/vm/out"
REPORT="$RUN/report.md"
fails=0

result() { # result PASS|FAIL "what" ["detail"]
    [ "$1" = FAIL ] && fails=$((fails + 1))
    printf -- '- **%s:** %s%s\n' "$1" "$2" "${3:+ ($3)}" >>"$REPORT"
}

{
    echo "# Data-drive run: $(basename "$RUN")"
    echo
    echo "Windows: $(grep -h -m1 OsName "$OUT/os.txt" 2>/dev/null | sed 's/.*: //') build $(grep -h -m1 OsBuildNumber "$OUT/os.txt" 2>/dev/null | sed 's/.*: //')"
    echo "Runner status: $( (tr -d '\r' <"$OUT/status.txt" | tr '\n' ' ') 2>/dev/null)"
    echo
    echo "## Results"
    echo
} >"$REPORT"

# 1. The filesystem as a whole, data checksums included.
if btrfs check --readonly --check-data-csum "$IMG" >"$RUN/check.txt" 2>&1; then
    result PASS "btrfs check, with data checksums" "check.txt"
else
    result FAIL "btrfs check, with data checksums" "see check.txt"
fi

# 2. Windows read every file Linux wrote, byte for byte.
if [ -f "$OUT/seed-read.sha256" ] && diff <(sort "$RUN/seed.sha256") <(tr -d '\r' <"$OUT/seed-read.sha256" | sort) >"$RUN/seed-read.diff"; then
    result PASS "Windows read all $(wc -l <"$RUN/seed.sha256") Linux files with the right hash"
else
    result FAIL "Windows read the Linux files" "see seed-read.diff"
fi

# 3. Linux reads back what Windows wrote.
rm -rf "$RUN/restored"
mkdir -p "$RUN/restored"
btrfs restore -s -x "$IMG" "$RUN/restored" >"$RUN/restore.txt" 2>&1
if [ -f "$OUT/win-written.sha256" ] && [ -d "$RUN/restored/win" ]; then
    (cd "$RUN/restored/win" && find . -type f -printf '%P\n' | LC_ALL=C sort | while IFS= read -r f; do
        printf '%s  %s\n' "$(sha256sum <"$f" | cut -d' ' -f1)" "$f"
    done) >"$RUN/win-restored.sha256"
    if diff <(LC_ALL=C sort "$RUN/win-restored.sha256") <(tr -d '\r' <"$OUT/win-written.sha256" | LC_ALL=C sort) >"$RUN/win-written.diff"; then
        result PASS "Linux read all $(wc -l <"$RUN/win-restored.sha256") Windows files with the right hash"
    else
        result FAIL "Linux read the Windows files" "see win-written.diff"
    fi
else
    result FAIL "Linux read the Windows files" "no Windows hash list, or no win folder on the disk"
fi

# 4. The Linux files are untouched after Windows used the disk.
if [ -d "$RUN/restored/seed" ]; then
    (cd "$RUN/restored/seed" && find . -type f -printf '%P\n' | LC_ALL=C sort | while IFS= read -r f; do
        printf '%s  %s\n' "$(sha256sum <"$f" | cut -d' ' -f1)" "$f"
    done) >"$RUN/seed-after.sha256"
    if diff <(LC_ALL=C sort "$RUN/seed.sha256") <(LC_ALL=C sort "$RUN/seed-after.sha256") >"$RUN/seed-after.diff"; then
        result PASS "the Linux files are unchanged after the Windows run"
    else
        result FAIL "the Linux files changed after the Windows run" "see seed-after.diff"
    fi
fi

# 5. Facts to read, not pass or fail.
before=$(cat "$RUN/compressed-before.txt" 2>/dev/null || echo 0)
after=$(btrfs inspect-internal dump-tree -t 5 "$IMG" | grep -c 'compression [1-3]')
roots=$(btrfs inspect-internal dump-tree -t root "$IMG" | grep -o 'name: [^ ]*' | sort -u | tr '\n' ' ')
{
    echo
    echo "## Facts"
    echo
    echo "- **Compressed extents:** $before after mkfs, $after after the Windows run."
    echo "- **Subvolume names in the root tree:** ${roots:-none}"
    echo "- **Windows subvolume check:** $( (tr -d '\r' <"$OUT/subvol.txt") 2>/dev/null)"
    echo "- **Alternate data stream read back:** $( (tr -d '\r' <"$OUT/ads-read.txt") 2>/dev/null)"
    echo "- **Windows file system name:** $( (tr -d '\r' <"$OUT/volumeinfo.txt") 2>/dev/null | grep -i 'File System Name' | sed 's/.*: //')"
    echo
    echo "Raw Windows output is in vm/out/."
} >>"$REPORT"

cat "$REPORT"
[ "$fails" -eq 0 ]
