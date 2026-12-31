#!/usr/bin/env bash
# Checks tools/release.sh on a small repository of its own. Stand-ins take the place of GitHub's program gh, of minisign and
# of the build.
# Usage: tests/release/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() {
    echo "FAIL: $*" >&2
    cat "$TMP/out" >&2; exit 1
}
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null LAB="$TMP/lab"
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com

mkdir "$TMP/bin"
cat >"$TMP/bin/gh" <<'SH'
#!/usr/bin/env bash
[ "$1" != auth ] || exit "${SIGNED_OUT:-0}"
[ ! -e "$TMP/gh-broken" ] || exit 1
case "$2" in
view) cat "$TMP/draft-$3" 2>/dev/null || exit 1 ;;
create) { echo "$@"; cat; } >"$TMP/page"; echo true >"$TMP/draft-$3"; rm -f "$TMP/uploads" ;;
upload) printf '%s\n' "${@:4}" >"$TMP/uploads" ;;
edit) echo false >"$TMP/draft-$3" ;;
esac
SH
# The signature is the name of the key.
cat >"$TMP/bin/minisign" <<'SH'
#!/usr/bin/env bash
[ "$4" = "$(cat "$6.minisig")" ]
SH
# DROP=1: the connection drops after a push. SILENT=1: GitHub doesn't answer a question.
cat >"$TMP/bin/git" <<SH
#!/usr/bin/env bash
[ "\$1" != ls-remote ] || [ -z "\${SILENT:-}" ] || exit 1
"$(command -v git)" "\$@" || exit
[ "\$1" != push ] || [ -z "\${DROP:-}" ]
SH
chmod +x "$TMP/bin/"*
export TMP PATH="$TMP/bin:$PATH"

git init -q --bare "$TMP/github"
git init -q -b main "$TMP/work"
cd "$TMP/work"
mkdir -p tools/lab apps/updater/src
cp "$HERE/../../tools/release.sh" tools/
cp "$HERE/../../tools/lab/env.sh" tools/lab/
cp "$HERE/../../apps/updater/src/key.rs" apps/updater/src/
cat >tools/release-files.sh <<'SH'
#!/usr/bin/env bash
mkdir -p "$2/files"
rm -f "$2/files/"*
echo "driver $1 of $(git rev-parse HEAD)" >"$2/files/btrfs.sys"
sum="$(sha256sum <"$2/files/btrfs.sys")"
echo "{\"files\": [{\"name\": \"btrfs.sys\", \"sha256\": \"${sum%% *}\"}]}" >"$2/files/update.json"
SH
chmod +x tools/release-files.sh
sed -i 's/^    None => ".*",$/    None => "RWright",/' apps/updater/src/key.rs
git add tools apps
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
# ready_and ANSWERS WORD TAG: the runs before it, with their work by hand, and then the release.
ready_and() {
    prepare "$2" "$3" || return
    release "$1" "$2"
}
prepare() {
    release y "$1" && says 'Make each line' || return
    git fetch -q
    git switch -q --detach origin/dev
    release y "$1" && says 'Sign the files' || return
    [ -z "$(git tag --list "$2")" ] || fail "it made a tag before the files were signed"
    echo RWright >"$TMP/lab/release/$2/files/update.json.minisig"
}
at() { git -C "$TMP/github" rev-parse "$1^{commit}" 2>/dev/null; }
says() { grep -q -- "$1" "$TMP/${2:-out}" || fail "it does not say: $1"; }

commit "feat(driver): one"
before="$(at main)"
release y || fail "it can't show what is new"
says 'Last release: none'
prepare minor v0.1.0 || fail "the steps before the first release"
release n minor || fail "a no is an error"
[ "$(at main)" = "$before" ] && [ -z "$(git tag)" ] || fail "a no changed something"
echo RWwrong >"$TMP/lab/release/v0.1.0/files/update.json.minisig"
! release y minor || fail "it takes the key of someone else"
says 'the signature is wrong'
echo RWright >"$TMP/lab/release/v0.1.0/files/update.json.minisig"
echo x >>"$TMP/lab/release/v0.1.0/files/btrfs.sys"
! release y minor || fail "it takes a changed file"
says 'changed after the build'
[ -z "$(git tag)" ] || fail "it made a tag with wrong files"
rm "$TMP/lab/release/v0.1.0/commit" "$TMP/lab/release/v0.1.0/files/update.json.minisig"
release y minor || fail "it does not build again"
says 'Sign the files'
echo RWright >"$TMP/lab/release/v0.1.0/files/update.json.minisig"
# Yes to the tag, and no to the page.
release $'y\nn' minor || fail "the first release"
[ "$(cat "$TMP/draft-v0.1.0")" = true ] || fail "it showed the page without a yes"
release y page v0.1.0 || fail "it can't show the page later"
[ "$(cat "$TMP/draft-v0.1.0")" = false ] || fail "the page stays hidden"
[ "$(grep -c /files/ "$TMP/uploads")" = 3 ] || fail "the wrong files are on the page"
[ "$(at main)" = "$(at dev)" ] && [ "$(at v0.1.0)" = "$(at dev)" ] || fail "main, dev and v0.1.0 differ"
says '--prerelease' page
says "--repo $TMP/github" page

release y patch || fail "nothing new is an error"
says 'dev has nothing new'
[ "$(git tag)" = v0.1.0 ] || fail "it released the same commit twice"

commit "fix(driver): two"
commit "docs: three"
echo x >stray
! prepare patch v0.1.1 || fail "it builds in a changed folder"
says 'not in dev'
rm stray "$TMP/lab/release/v0.1.1/changes.txt"
ready_and $'y\ny' patch v0.1.1 || fail "the second release"
[ "$(at v0.1.1)" = "$(at dev)" ] || fail "no v0.1.1"
says '- fix(driver): two' page
says 'may lose files' page
! grep -qE 'docs: three|: one' "$TMP/page" || fail "the page lists an old change, or a page"

commit "feat: more"
ready_and $'y\ny' minor v0.2.0 || fail "a minor release after a patch"
[ "$(at v0.2.0)" = "$(at dev)" ] || fail "no v0.2.0"

commit "feat: four"
prepare major v1.0.0 || fail "the steps before v1.0.0"
touch "$TMP/gh-broken"
! release $'y\ny' major || fail "a missing page is no error"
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
! ready_and $'y\ny' minor v1.1.0 || fail "a refused push is no error"
[ "$(at main)" = "$before" ] && [ -z "$(git tag --list v1.1.0)" ] || fail "a refused push left something"
rm "$TMP/github/hooks/update"

! SIGNED_OUT=1 release y minor || fail "it goes on without gh"
says 'not signed in'
[ -z "$(git tag --list v1.1.0)" ] || fail "it made a tag without gh"

DROP=1 release $'y\ny' minor || fail "it gives up, but GitHub took the push"
[ "$(at v1.1.0)" = "$(at dev)" ] && [ "$(at main)" = "$(at dev)" ] || fail "no v1.1.0"
says '- fix: five' page
commit "fix: six"
prepare patch v1.1.1 || fail "the steps before v1.1.1"
! DROP=1 SILENT=1 release y patch || fail "no answer is no error"
says 'tools/release.sh page v1.1.1'
release y page v1.1.1 || fail "it can't make the page after a lost connection"
says '- fix: six' page

commit "fix: seven"
git push -q origin "$(git commit-tree -p origin/main -m stray 'HEAD^{tree}'):refs/heads/main"
before="$(at main)"
! release y minor || fail "it ignores a commit that only main has"
says "dev doesn't have"
[ "$(at main)" = "$before" ] || fail "it moved main"
! release y wrong || fail "it takes a wrong word"
echo "PASS: a release moves main to dev, and gets one tag and one page"
