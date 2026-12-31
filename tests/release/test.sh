#!/usr/bin/env bash
# Checks tools/release.sh on a small repository of its own. A stand-in takes the place of GitHub's program, gh.
# Usage: tests/release/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() {
    echo "FAIL: $*" >&2
    cat "$TMP/out" >&2; exit 1
}
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com

mkdir "$TMP/bin"
cat >"$TMP/bin/gh" <<'SH'
#!/usr/bin/env bash
[ "$1" != auth ] || exit 0
[ ! -e "$TMP/gh-broken" ] || exit 1
{ echo "$@"; cat; } >"$TMP/page"
SH
chmod +x "$TMP/bin/gh"
export TMP PATH="$TMP/bin:$PATH"

git init -q --bare "$TMP/github"
git init -q -b main "$TMP/work"
cd "$TMP/work"
mkdir tools
cp "$HERE/../../tools/release.sh" tools/
git add tools
git commit -q -m "feat: start"
git remote add origin "$TMP/github"
git push -q origin main main:dev
# New work comes from another computer, so the command must fetch it.
git clone -q -b dev "$TMP/github" "$TMP/other"
commit() {
    git -C "$TMP/other" commit -q --allow-empty -m "$1"
    git -C "$TMP/other" push -q origin dev
}
release() { # release ANSWER ARGS...
    local answer="$1"
    shift
    tools/release.sh "$@" <<<"$answer" >"$TMP/out" 2>&1
}
at() { git -C "$TMP/github" rev-parse "$1^{commit}" 2>/dev/null; }
says() { grep -q -- "$1" "$TMP/${2:-out}" || fail "it does not say: $1"; }

commit "feat(driver): one"
before="$(at main)"
release y || fail "it can't show what is new"
says 'Last release: none'
release n minor || fail "a no is an error"
[ "$(at main)" = "$before" ] && [ -z "$(git tag)" ] || fail "a no changed something"
release y minor || fail "the first release"
[ "$(at main)" = "$(at dev)" ] && [ "$(at v0.1.0)" = "$(at dev)" ] || fail "main, dev and v0.1.0 differ"
says '--prerelease' page

release y patch || fail "nothing new is an error"
says 'dev has nothing new'
[ "$(git tag)" = v0.1.0 ] || fail "it released the same commit twice"

commit "fix(driver): two"
commit "docs: three"
release y patch || fail "the second release"
[ "$(at v0.1.1)" = "$(at dev)" ] || fail "no v0.1.1"
says '- fix(driver): two' page
says 'may lose files' page
! grep -qE 'docs: three|: one' "$TMP/page" || fail "the page lists an old change, or a page"

commit "feat: more"
release y minor || fail "a minor release after a patch"
[ "$(at v0.2.0)" = "$(at dev)" ] || fail "no v0.2.0"

commit "feat: four"
touch "$TMP/gh-broken"
! release y major || fail "a missing page is no error"
says 'tools/release.sh page v1.0.0'
rm "$TMP/gh-broken"
release y page v1.0.0 || fail "it can't make the page again"
says '- feat: four' page
! grep -q -- '--prerelease' "$TMP/page" || fail "v1.0.0 is a pre-release"

commit "fix: five"
# GitHub refuses the tag: main must stay too.
# shellcheck disable=SC2016  # for the shell of the hook
printf '#!/bin/sh\ncase "$1" in refs/tags/*) exit 1 ;; esac\n' >"$TMP/github/hooks/update"
chmod +x "$TMP/github/hooks/update"
before="$(at main)"
! release y minor || fail "a refused push is no error"
[ "$(at main)" = "$before" ] && [ -z "$(git tag --list v1.1.0)" ] || fail "a refused push left something"
rm "$TMP/github/hooks/update"

git push -q origin "$(git commit-tree -p origin/main -m stray 'HEAD^{tree}'):refs/heads/main"
before="$(at main)"
! release y minor || fail "it ignores a commit that only main has"
says "dev doesn't have"
[ "$(at main)" = "$before" ] || fail "it moved main"
! release y wrong || fail "it takes a wrong word"
echo "PASS: a release moves main to dev, and gets one tag and one page"
