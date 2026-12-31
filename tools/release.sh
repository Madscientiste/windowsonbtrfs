#!/usr/bin/env bash
# Release what is on dev: main moves to the same commit, which gets a version tag and a release page on GitHub.
# Usage: tools/release.sh                       shows the last release and what is new since then
#        tools/release.sh patch|minor|major     makes the next release, after you say yes
#        tools/release.sh page vX.Y.Z           makes the page of a tag again, when that step failed
# Only the tag holds the version of the project. It needs gh, signed in as the maintainer.
set -euo pipefail
usage="usage: tools/release.sh [patch|minor|major], or tools/release.sh page vX.Y.Z"
die() {
    echo "error: $*" >&2; exit 1
}
cd "$(dirname "$0")/.."

# The text of the tag is the text of the page.
make_page() {
    [ "$(git cat-file -t "refs/tags/$1" 2>/dev/null)" = tag ] || die "$1 is not a release tag"
    # Experimental, so GitHub calls every version below 1.0 a pre-release.
    local flags=()
    [[ "$1" != v0.* ]] || flags=(--prerelease)
    git for-each-ref --format='%(contents)' "refs/tags/$1" |
        gh release create "$1" --repo "$(git remote get-url origin)" --verify-tag --title "$1" --notes-file - "${flags[@]}" ||
        die "$1 is on GitHub, but its page is missing. Try again with: tools/release.sh page $1"
}

case "$#:${1:-}" in
0: | 1:patch | 1:minor | 1:major | 2:page) ;;
*) die "$usage" ;;
esac
git fetch -q --tags origin +refs/heads/main:refs/remotes/origin/main +refs/heads/dev:refs/remotes/origin/dev
if [ "${1:-}" = page ]; then
    make_page "$2"
    exit
fi

dev="$(git rev-parse origin/dev)"
main="$(git rev-parse origin/main)"
git merge-base --is-ancestor "$main" "$dev" ||
    die "main holds a commit that dev doesn't have. Bring it into dev with a pull request first"
last="$(git tag --list 'v*' --merged "$main" --sort=-v:refname | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | head -1 || true)"
if [ -n "$last" ]; then
    [ "$(git rev-parse "$last^{commit}")" != "$dev" ] || {
        echo "$last is the last release, and dev has nothing new"; exit
    }
    changes="$(git log --no-merges --format='- %s' "$last..$dev" | grep -E '^- (feat|fix)(\([^)]*\))?!?: ' || true)"
    notes="${changes:-No new feature and no fix. Only pages, tests or tools changed.}"
else
    roadmap=https://github.com/Madscientiste/windowsonbtrfs/blob/main/docs/roadmap.md
    notes="The first release. The [roadmap]($roadmap) says what works, and which bugs are known."
fi
notes+=$'\n\n'"This is experimental, and it may lose files. Make a backup on another disk first."

echo "Last release: ${last:-none}"
printf 'New on dev, at %s:\n\n%s\n\n' "$(git rev-parse --short "$dev")" "$notes"
[ "$#" = 1 ] || exit 0

IFS=. read -r major minor patch <<<"${last#v}"
case "$1" in
patch) tag="v${major:-0}.${minor:-0}.$((${patch:-0} + 1))" ;;
minor) tag="v${major:-0}.$((${minor:-0} + 1)).0" ;;
major) tag="v$((${major:-0} + 1)).0.0" ;;
esac
gh auth status >/dev/null 2>&1 || die "gh is not signed in. Run: gh auth login"
answer=
read -r -p "Move main to dev and release it as $tag, for everyone? [y/N] " answer || true
[[ "$answer" = [yY] ]] || {
    echo "Nothing changed."; exit
}

git tag -a --cleanup=whitespace -m "$notes" "$tag" "$dev"
# A stopped run must not leave a tag that blocks the next one.
trap 'git tag -d "$tag" >/dev/null 2>&1' EXIT
# Both or none. Without force, main can only move forward.
git push -q --atomic origin "$dev:refs/heads/main" "refs/tags/$tag" || {
    # The connection can also drop after GitHub took it.
    there="$(git ls-remote origin "refs/tags/$tag")" ||
        die "GitHub doesn't answer. Later, run: tools/release.sh page $tag. If that says it is no release tag, release again"
    [ "${there%%[[:space:]]*}" = "$(git rev-parse "refs/tags/$tag")" ] || die "GitHub did not take $tag. Nothing changed"
}
trap - EXIT
make_page "$tag"
