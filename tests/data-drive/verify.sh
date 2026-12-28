#!/usr/bin/env bash
# Checks a data-drive run from Linux and writes RUN/report.md.
# Usage: tests/data-drive/verify.sh RUN_DIR
set -uo pipefail

. "$(dirname "$0")/../../tools/lab/env.sh"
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

# win FILE: a text file from Windows PowerShell, which writes UTF-16, as plain text.
win() { iconv -f UTF-16 -t UTF-8 "$OUT/$1" 2>/dev/null | tr -d '\r'; }

{
    echo "# Data-drive run: $(basename "$RUN")"
    echo
    echo "Windows: $(win os.txt | grep OsName | sed 's/.*: //') build $(win os.txt | grep OsBuildNumber | sed 's/.*: //')"
    echo "Runner status: $(win status.txt | tr '\n' ' ')"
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
roots=$(btrfs inspect-internal dump-tree -t root "$IMG" | sed -n 's/.*root ref key .* name //p' | tr '\n' ' ')
{
    echo
    echo "## Facts"
    echo
    echo "- **Compressed extents:** $before after mkfs, $after after the Windows run."
    echo "- **Subvolumes Linux sees:** ${roots:-none}"
    echo "- **Windows subvolume check:** $(win subvol.txt)"
    echo "- **Alternate data stream read back:** $(win ads-read.txt)"
    echo "- **Name WinBtrfs gives fsutil:** $(win volumeinfo.txt | grep 'File System Name' | sed 's/.*: //')"
    echo
    echo "Raw Windows output is in vm/out/."
} >>"$REPORT"

cat "$REPORT"
[ "$fails" -eq 0 ]
