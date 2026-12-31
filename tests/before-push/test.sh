#!/usr/bin/env bash
# Checks tools/check/push.py and its hook on a small repository of its own. A stand-in takes the place of check.sh.
# Usage: tests/before-push/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() {
    echo "FAIL: $*" >&2
    sed 's/^/    /' "$TMP/said" >&2
    exit 1
}
export HOME="$TMP/home" LOGNAME=realuser WOB_PRIVATE="$TMP/words"
export GIT_CONFIG_GLOBAL="$TMP/gitconfig" GIT_CONFIG_SYSTEM=/dev/null
mkdir "$HOME" "$TMP/bin"
git config --global user.name Ada
git config --global user.email ada@example.com
echo 'echo dev' >"$TMP/bin/gh"
sed -i '1i #!/bin/sh' "$TMP/bin/gh"
chmod +x "$TMP/bin/gh"
export PATH="$TMP/bin:$PATH"

git init -q --bare "$TMP/github"
git init -q -b dev "$TMP/work"
cd "$TMP/work"
mkdir -p tools/check .githooks
cp "$HERE/../../tools/check/push.py" tools/check/
cp -P "$HERE"/../../.githooks/* .githooks/
cat >tools/check/check.sh <<'SH'
#!/bin/sh
echo "$@" >>"$CHECKED"
[ ! -e "$BROKEN" ] || { echo "error: no Docker"; exit 1; }
! git show "$2:code.c" 2>/dev/null | grep -q bad || { echo "code.c: lines is 501"; echo "FAIL: 1 counts are too high."; exit 1; }
SH
chmod +x tools/check/check.sh
export CHECKED="$TMP/checked" BROKEN="$TMP/broken"
echo 'such as /home/me and 192.168.1.20' >example.md
printf 'a \303\251\n' >accent.md
git add . && git commit -q -m "feat: start"
git remote add origin "$TMP/github"
git push -q origin dev
start="$(git rev-parse HEAD)"
printf '# mine\n\nblue-?whale\n' >"$WOB_PRIVATE"

# push CODE: runs it on the commits since the start, and keeps what it says.
push() {
    local code=0
    tools/check/push.py "${@:2}" >"$TMP/said" 2>&1 || code=$?
    [ "$code" = "$1" ] || fail "it ended with $code, not $1"
}
says() { grep -qE -- "$1" "$TMP/said" || fail "it did not say '$1'"; }
silent() { ! grep -qiE -- "$1" "$TMP/said" || fail "it showed '$1'"; }
again() { git reset -q --hard "$start"; }
add() { # add FILE TEXT [MESSAGE]
    printf '%b\n' "$2" >>"$1"
    git add "$1" && git commit -q -m "${3:-fix: a thing}"
}

echo "== a good change"
add new.md "hello from /home/me and 192.168.1.20"
add accent.md "another \303\251 in a file that had one"
push 0
says '^PASS: 2 commits, 2 changed lines'
[ "$(cat "$CHECKED")" = "commit $(git rev-parse HEAD)" ] || fail "it did not check the code of the commit"

echo "== private text, also in an older commit, in a message and in a program"
add secret.md "one\nthe Blue-Whale server\nmore"
echo gone >secret.md && git commit -q -a -m "fix: remove it"
# In two halves, because this file is pushed too.
add home.md "see /home/""realname/notes"
add net.md "at 10.20"".30.40"
add user.md "ask realuser"
add x.md x "fix: a thing

for the bluewhale"
printf 'MZ\0b\0l\0u\0e\0w\0h\0a\0l\0e\0' >tool.exe && git add tool.exe && git commit -q -m "feat: a program"
push 1
says '^secret.md:2: line 3 of your list of private words \(commit '
says '^home.md:1: a home folder'
says '^net.md:1: an address of a private network'
says '^user.md:1: your user name'
says '^commit .*, line 3 of its message: line 3 of your list'
says '^tool.exe: line 3 of your list'
says '^FAIL: 6 problems'
silent 'blue-?whale'
silent 'realname'
silent '10\.20'
silent 'realuser'

echo "== a merge"
again
git switch -q -c side && add side.md side && git switch -q dev && add main.md main
git merge -q --no-commit side && echo "the blue whale, bluewhale" >>side.md && git add side.md && git commit -q -m "merge side"
push 1
says '^side.md:2: line 3 of your list'
again
git switch -q -c next && add old.md bluewhale && git update-ref refs/remotes/origin/next HEAD && git switch -q dev
add main.md main && git merge -q --no-edit next
push 0 origin/next # its line was public before

echo "== an AI as an author, and other characters"
again
add a.md a "fix: a thing

Co-Authored-By: Claude <noreply@anthropic.com>"
add b.md b "fix: a \342\206\222 b"
add c.md "a \342\206\222 b"
GIT_AUTHOR_NAME="Claude" add d.md d
push 1
says ', line 3 of its message: an AI as an author'
says '^c.md:1: a character outside plain ASCII'
says 'an AI is its author'
again
add a.md "Claude Opus may write code here" "docs: name Claude Opus"
push 0

echo "== bad code, and checks that can't run"
add code.c bad
push 1
says '^code.c: lines is 501'
touch "$BROKEN"
push 2
says 'no Docker'
says 'nobody knows if this is fine'
rm "$BROKEN"
again
push 2 origin/nowhere
says 'there is no branch origin/nowhere'
echo '(' >"$TMP/bad-words"
WOB_PRIVATE="$TMP/bad-words" push 2
says 'line 1 of bad-words is no regular expression'
WOB_PRIVATE="$TMP/none" push 0
says 'you have no list of private words'

echo "== a large change is only a note"
add big.md "$(seq 701)"
push 0
says '^note: 701 changed lines against origin/dev'

echo "== the text of a pull request"
again
printf '## Why\n\nThe bluewhale \342\200\224 broke.\n' >"$TMP/body.md"
push 1 --text "$TMP/body.md"
says '^body.md:3: line 3 of your list'
says '^body.md:3: a character outside'
printf 'Built by Claude Opus 5.6 at high effort.\n' >"$TMP/body.md"
push 0 --text "$TMP/body.md"

echo "== the hook checks each branch that is pushed, and a person's own hook still runs"
mkdir "$TMP/own"
printf '#!/bin/sh\ncat >"%s"\n' "$TMP/own-hook" >"$TMP/own/pre-push"
chmod +x "$TMP/own/pre-push"
git config --global core.hooksPath "$TMP/own"
git config core.hooksPath .githooks
git switch -q -c secret && add secret.md bluewhale && git switch -q dev
: >"$CHECKED"
! git push -q origin dev:good secret >"$TMP/said" 2>&1 || fail "it pushed private text"
says '^secret.md:1: line 3 of your list'
[ "$(wc -l <"$CHECKED")" = 2 ] || fail "it did not check the code of both branches"
[ "$(wc -l <"$TMP/own-hook")" = 2 ] || fail "the person's own hook did not hear what is pushed"
git push -q origin dev:good >"$TMP/said" 2>&1 || fail "it refused a good branch"
git push -q origin --delete good >"$TMP/said" 2>&1 || fail "it refused to delete a branch"
echo "PASS: what a push makes public is checked first"
