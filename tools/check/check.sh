#!/usr/bin/env bash
# Checks the code with the tools of tools/check/Dockerfile.
# Usage: tools/check/check.sh [--all | commit COMMIT | update]
#   Without an argument, it checks the files that are staged for the next commit.
#   --all: every file as it is now, staged or not
#   commit COMMIT: every file as it is in that commit
#   update: checks every file too, and writes the counts that went down to tools/check/baseline.txt
set -euo pipefail
. "$(dirname "$0")/../lab/env.sh"
case "${1:-}" in
    "") MODE=staged ;;
    --all) MODE=all ;;
    commit) MODE=all COMMIT="${2:?which commit?}" ;;
    update) MODE=update ;;
    *) die "usage: tools/check/check.sh [--all | commit COMMIT | update]" ;;
esac
cd "$ROOT"
OUT="$ROOT/target/check" CARGO="$LAB/cache/check/cargo"
mkdir -p "$OUT/tree" "$CARGO"
exec 9>"$OUT/lock"
flock 9

# The tools get a copy, so that a file with half of its changes staged is checked as it will be committed.
if [ "$MODE" = staged ]; then
    tree="$(git write-tree)"
    base=HEAD
    # A merge brings in lines that were checked before.
    ! git rev-parse -q --verify MERGE_HEAD >/dev/null || base=MERGE_HEAD
    git diff --name-only -z --no-renames "$base" "$tree" >"$OUT/files"
    [ -s "$OUT/files" ] || exit 0
else
    if [ -n "${COMMIT:-}" ]; then
        tree="$(git rev-parse --verify "$COMMIT^{tree}")"
    else
        cp "$(git rev-parse --git-path index)" "$OUT/index-all"
        GIT_INDEX_FILE="$OUT/index-all" git add -A
        tree="$(GIT_INDEX_FILE="$OUT/index-all" git write-tree)"
    fi
    base="$(git merge-base "${COMMIT:-HEAD}" "$(tools/dev.sh)" 2>/dev/null)" || base="${COMMIT:-HEAD}"
    git ls-tree -r -z --name-only "$tree" >"$OUT/files"
fi
# A person's own settings of Git must not change how this looks.
git -c core.quotePath=false diff -U0 --inter-hunk-context=0 --no-color --no-ext-diff --no-textconv --src-prefix=a/ --dst-prefix=b/ "$base" "$tree" \
    -- '*.c' '*.h' '*.cpp' '*.hpp' '*.cc' ':!system/*/libs/' >"$OUT/changed.diff"
# Files that stay the same keep their date, so Cargo only builds what changed.
GIT_INDEX_FILE="$OUT/index" git --work-tree="$OUT/tree" read-tree --reset -u "$tree"

IMAGE="wob-check:$(sha256sum "$OUT/tree/tools/check/Dockerfile" | cut -c 1-12)"
docker image inspect "$IMAGE" >/dev/null 2>&1 || {
    echo "Building the tools, once" >&2
    docker build -q -t "$IMAGE" - <"$OUT/tree/tools/check/Dockerfile" >/dev/null
}
# Docker refuses more processors than there are.
cpus="$(nproc)"
[ "$cpus" -le 8 ] || cpus=8
in_docker() {
    docker run --rm --cpus "$cpus" --memory 6g --user "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/cargo \
        -v "$CARGO:/cargo" -v "$OUT/tree:/repo:ro" -v "$OUT:/out" -w /repo "$@"
}
fetched="$CARGO/fetched-$(sha256sum "$OUT/tree/Cargo.lock" | cut -c 1-12)"
[ -e "$fetched" ] || {
    in_docker "$IMAGE" cargo fetch --quiet --locked
    touch "$fetched"
}
in_docker --network none "$IMAGE" python3 -I tools/check/run.py "$MODE"
[ "$MODE" != update ] || cp "$OUT/baseline.txt" tools/check/baseline.txt
