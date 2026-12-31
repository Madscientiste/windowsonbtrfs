#!/usr/bin/env bash
# Release what is on dev: main moves to the same commit, which gets a version tag and a release page on GitHub.
# Usage: tools/release.sh                       shows the last release and what is new since then
#        tools/release.sh patch|minor|major     makes the next release, after you say yes twice
#        tools/release.sh page vX.Y.Z           makes the page of a tag again, when that step failed
# The first run writes the list of changes, the second one builds the files, and the third one releases them. After each
# of the first two, it stops and says what you have to do. docs/signing.md has all the steps.
# Only the tag holds the version of the project. It needs gh, signed in as the maintainer, and minisign.
set -euo pipefail
usage="usage: tools/release.sh [patch|minor|major], or tools/release.sh page vX.Y.Z"
cd "$(dirname "$0")/.."
. tools/lab/env.sh

has_key() {
    PUBLIC="$(sed -n 's/^    None => "\(.*\)",$/\1/p' apps/updater/src/key.rs)"
    [ -n "$PUBLIC" ] || die "apps/updater/src/key.rs has no public key yet. docs/signing.md says how to make it"
}

# files_of TAG: stops when a file misses, or when somebody else signed them.
files_of() {
    has_key
    FILES="$LAB/release/$1/files"
    [ -f "$FILES/update.json.minisig" ] || {
        printf 'Sign the files with your key. Then run this again:\n\n  minisign -S -s YOUR.key -m %s\n' "$FILES/update.json"
        exit
    }
    minisign -V -q -P "$PUBLIC" -m "$FILES/update.json" || die "the signature is wrong, or not from the key of apps/updater/src/key.rs"
    jq -r '.files[] | "\(.sha256)  \(.name)"' "$FILES/update.json" | (cd "$FILES" && sha256sum -c --quiet) || die "a file changed after the build"
}

yes_to() {
    local answer=
    read -r -p "$1 [y/N] " answer || true
    [[ "$answer" = [yY] ]]
}

# The text of the tag is the text of the page. Nobody sees the page before it has all files and you said yes, so a stopped
# upload never offers half a release.
make_page() {
    [ "$(git cat-file -t "refs/tags/$1" 2>/dev/null)" = tag ] || die "$1 is not a release tag"
    local repo again="Try again with: tools/release.sh page $1" flags=(--draft)
    repo="$(git remote get-url origin)"
    files_of "$1"
    # Experimental, so GitHub calls every version below 1.0 a pre-release.
    [[ "$1" != v0.* ]] || flags+=(--prerelease)
    if [ "$(gh release view "$1" --repo "$repo" --json isDraft --jq .isDraft 2>/dev/null || true)" != true ]; then
        git for-each-ref --format='%(contents)' "refs/tags/$1" |
            gh release create "$1" --repo "$repo" --verify-tag --title "$1" --notes-file - "${flags[@]}" ||
            die "$1 is on GitHub, but its page is missing. $again"
    fi
    gh release upload "$1" "$FILES"/* --repo "$repo" --clobber || die "the page of $1 misses files, and nobody sees it yet. $again"
    yes_to "The hidden page of $1 has all files. Show it to everyone? WoB Manager offers it then." || {
        echo "Nobody sees it yet. Later, run: tools/release.sh page $1"; exit
    }
    gh release edit "$1" --repo "$repo" --draft=false || die "nobody sees the page of $1 yet. $again"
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
notes+=$'\n\n'"Do you have Windows on btrfs already? Download \`WoB-Manager-Setup.exe\` below and open it. Then it finds new versions by"
notes+=" itself. Windows may warn that it doesn't know this file, because it has no paid certificate."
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
has_key
OUT="$LAB/release/$tag"
mkdir -p "$OUT"
if [ ! -f "$OUT/changes.txt" ]; then
    # "- fix(driver): keep the time of a file" becomes "Keep the time of a file".
    sed -nE 's/^- [a-z]+(\([^)]*\))?!?: (.*)/\u\2/p' <<<"$notes" >"$OUT/changes.txt"
    echo "Make each line of $OUT/changes.txt plain: people read it in WoB Manager. Then run this again."
    exit
fi
# The files have to come from the commit that gets the tag.
if [ "$(cat "$OUT/commit" 2>/dev/null)" != "$dev" ]; then
    [ "$(git rev-parse HEAD)" = "$dev" ] || die "this folder is not at dev. Run: git switch --detach origin/dev"
    [ -z "$(git status --porcelain)" ] || die "there are changes here that are not in dev"
    tools/release-files.sh "${tag#v}" "$OUT"
    echo "$dev" >"$OUT/commit"
fi
files_of "$tag"
gh auth status >/dev/null 2>&1 || die "gh is not signed in. Run: gh auth login"
yes_to "Move main to dev and give it the tag $tag, for everyone?" || {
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
