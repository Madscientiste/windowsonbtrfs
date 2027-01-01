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
cp "$HERE/../../tools/dev.sh" tools/
cp -P "$HERE"/../../.githooks/* .githooks/
cat >tools/check/check.sh <<'SH'
#!/bin/sh
echo "$@" >>"$CHECKED"
[ ! -e "$BROKEN" ] || { echo "error: no Docker"; echo "for the bluewhale"; exit 1; }
! git show "$2:code.c" 2>/dev/null | grep -q bad || { echo "code.c: lines is 501"; echo "    the bluewhale: too long"; echo "FAIL: 1 counts are too high."; exit 1; }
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
add new.md "hello from /home/me. And 192.168.1.20, version 10.2.1 and 10.0.3, C:\\\\Users\\\\Public, api/Users/list"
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
add windows.md "C:\\\\Users\\\\""realname"
add mac.md "/Users/""realname"
add disk.md "/mnt/old/home/""realname/x"
add mail.md "to ada@""example.com"
add user.md "ask realuser"
add x.md x "fix: a thing

for the bluewhale"
printf 'MZ\0b\0l\0u\0e\0w\0h\0a\0l\0e\0' >tool.exe && git add tool.exe && git commit -q -m "feat: a program"
push 1
says '^secret.md:2: line 3 of your list of private words \(commit '
says '^home.md:1: a home folder'
says '^net.md:1: an address of a private network'
says '^user.md:1: your user name'
says '^windows.md:1: a home folder'
says '^mac.md:1: a home folder'
says '^disk.md:1: a home folder'
says '^mail.md:1: your e-mail address'
says '^commit .*, line 3 of its message: line 3 of your list'
says '^tool.exe: line 3 of your list'
says '^FAIL: 10 problems'
silent 'blue-?whale'
silent 'realname'
silent '10\.20'
silent 'realuser'

echo "== the name of this computer"
again
computer="$(python3 -c 'import socket; print(socket.gethostname().split(".")[0])')"
if [ "${#computer}" -gt 3 ]; then
    add host.md "on $computer"
    push 1
    says '^host.md:1: the name of this computer'
fi

echo "== a program that is gone again, the name of a file, and an author"
again
printf 'MZ\0b\0l\0u\0e\0w\0h\0a\0l\0e\0' >tool.exe && git add tool.exe && git commit -q -m "feat: a program"
printf 'MZ\0' >tool.exe && git add tool.exe && git commit -q -m "fix: another one"
git mv example.md bluewhale.md && git commit -q -m "docs: a better name"
printf 'x\n\303\251\n/home/%s\n' realname >>bluewhale.md && git add bluewhale.md
GIT_AUTHOR_NAME="Blue-Whale" git commit -q -m "docs: more"
push 1
says '^tool.exe: line 3 of your list'
says '^the name of a file: line 3 of your list'
says '^commit .*: its author holds line 3 of your list'
says '^\(a file with a private name\):4: a home folder'
silent 'blue-?whale'

echo "== a merge"
again
git switch -q -c side && add side.md side && git switch -q dev && add main.md main
git merge -q --no-commit side && echo "the blue whale, bluewhale" >>side.md && git add side.md && git commit -q -m "merge side"
push 1
says '^side.md:2: line 3 of your list'
says '^FAIL: 1 problems'
again
git switch -q -c next && printf 'MZ\0bluewhale' >bluewhale.exe && git add bluewhale.exe && add old.md bluewhale && git update-ref refs/remotes/origin/next HEAD && git switch -q dev
add main.md main && git merge -q --no-edit next
push 0 origin/next # its line and its program were public before
again
git switch -q -c lower && git update-ref refs/remotes/origin/lower HEAD && git switch -q dev
add public.md bluewhale && git update-ref refs/remotes/origin/dev HEAD
git switch -q -c upper lower && add upper.md upper && git merge -q --no-edit dev
push 0 origin/lower # the line came from dev, and is public too
says '^PASS: 2 commits'
git switch -q dev && git update-ref refs/remotes/origin/dev "$start"

echo "== a fork: origin has an old dev, and the one of the real project is newer"
again
add public.md bluewhale && git update-ref refs/wob/dev HEAD && add mine.md mine
push 0
says '^PASS: 1 commits, 1 changed lines against refs/wob/dev'
# A remote of the real project goes before it, whatever its name is.
git remote add theirs git@github.com:madscientiste/WindowsOnBtrfs.git && git update-ref refs/remotes/theirs/dev "$start"
push 1
says '^public.md:1: line 3 of your list'
git remote remove theirs && git update-ref -d refs/wob/dev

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
GIT_AUTHOR_NAME="Jean-Claude" GIT_COMMITTER_EMAIL="jean.claude@example.org" add a.md \
    "Claude Opus may write code here" "docs: name Claude Opus

Co-Authored-By: Marie-Claude <marie@example.org>"
push 0

echo "== the screens of wob may draw lines, and nothing else"
again
mkdir -p apps/wob/src/ui
add apps/wob/src/ui/bar.rs '"\342\225\260\342\224\200" "\342\224\201"'
push 0
add apps/wob/src/ui/arrow.rs '"\342\206\222"'
add bar.md '\342\224\200'
push 1
says '^apps/wob/src/ui/arrow.rs:1: a character outside plain ASCII'
says '^bar.md:1: a character outside plain ASCII'
says '^FAIL: 2 problems'

echo "== bad code, and checks that can't run"
add code.c bad
push 1
says '^code.c: lines is 501'
says '^\(a line with private text\)'
silent bluewhale
touch "$BROKEN"
push 2
says 'no Docker'
says 'nobody knows if this is fine'
silent bluewhale
rm "$BROKEN"
again
push 2 origin/nowhere
says 'there is no branch origin/nowhere'
echo '(bluewhale' >"$TMP/bad-words"
WOB_PRIVATE="$TMP/bad-words" push 2
says 'line 1 of your list of private words is no regular expression'
silent bluewhale
printf 'bl\374whale\n' >"$TMP/bad-words"
WOB_PRIVATE="$TMP/bad-words" push 2
says 'not UTF-8'
WOB_PRIVATE="$TMP/none" push 0
says 'you have no list of private words'

echo "== the name of the branch"
git switch -q -c fix-blue-whale && push 1 && git switch -q dev
says '^the name of the branch: line 3 of your list'
silent 'blue-?whale'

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
! git push -q origin dev:for-bluewhale >"$TMP/said" 2>&1 || fail "it pushed a branch with a private name"
says '^the name of the branch: line 3 of your list'
git push -q origin dev:good >"$TMP/said" 2>&1 || fail "it refused a good branch"
git push -q origin --delete good >"$TMP/said" 2>&1 || fail "it refused to delete a branch"
git tag v1
git push origin v1 >"$TMP/said" 2>&1 || fail "it refused a tag"
says 'this pushes a tag too, and nothing checks it'
echo "PASS: what a push makes public is checked first"
