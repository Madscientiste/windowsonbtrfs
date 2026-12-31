#!/usr/bin/env bash
# Checks how tools/wob gets its program, with Rust, with only Docker, and with none. Stand-ins take their place.
# Usage: tests/wob-command/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() {
    echo "FAIL: $*" >&2
    cat "$TMP/log" >&2; exit 1
}

export LAB="$TMP/lab"
mkdir -p "$TMP/bin" "$TMP/docker" "$TMP/rust" "$TMP/root/tools/lab" "$TMP/root/tools/check" "$TMP/root/apps/wob/src"
cp "$HERE"/../../tools/{wob,cargo.sh} "$TMP/root/tools/"
cp "$HERE/../../tools/lab/env.sh" "$TMP/root/tools/lab/"
cp "$HERE/../../tools/check/Dockerfile" "$TMP/root/tools/check/"
touch "$TMP/root"/{Cargo.toml,Cargo.lock,apps/wob/Cargo.toml}
echo one >"$TMP/root/apps/wob/src/main.rs"
git init -q "$TMP/root"
# Everything of this computer, but not its Rust and its Docker.
for tool in bash cat chattr chmod cp cut dirname find flock git id mkdir mv nproc sed sha256sum sleep sort stat touch; do
    ln -s "$(command -v "$tool")" "$TMP/bin/"
done
cat >"$TMP/docker/docker" <<'SH'
#!/usr/bin/env bash
case "$1 $2" in
    "image inspect") [ -e "$LAB/image" ]; exit ;;
    "build "*) cat >"$LAB/image"; exit ;;
esac
for part in "--user $(id -u):$(id -g)" "CARGO_TARGET_DIR=$PWD/target/docker"; do
    [[ " $* " == *" $part "* ]] || { echo "Docker did not get $part" >&2; exit 1; }
done
echo built >>"$LAB/builds"
sleep 0.3
out="target/docker/x86_64-unknown-linux-gnu/debug"
mkdir -p "$out"
{ echo '#!/bin/sh'; echo "echo \${0##*/} $(cat "$SOURCE") in \$PWD\$(printf ' [%s]' \"\$@\")"; } >"$out/wob"
chmod +x "$out/wob"
[ "$(<"$SOURCE")" != broken ]
SH
cat >"$TMP/rust/cargo" <<'SH'
#!/usr/bin/env bash
echo "cargo$(printf ' [%s]' "$@")"
SH
chmod +x "$TMP/docker/docker" "$TMP/rust/cargo"
export SOURCE="$TMP/root/apps/wob/src/main.rs"
wob() { # wob WANTED PATH: starts it in another folder, and compares what it prints
    local said
    said="$(cd "$TMP/docker" && PATH="$2" "$TMP/root/tools/wob" test 'two words' 2>"$TMP/log")" || fail "it ended with $?"
    [ "$said" = "$1" ] || fail "it said '$said', not '$1'"
}
builds() { [ "$(wc -l <"$LAB/builds")" = "$1" ] || fail "$2"; }
only_docker="$TMP/docker:$TMP/bin"

first="wob one in $TMP/docker [test] [two words]"
wob "$first" "$only_docker" &
other=$!
wob "$first" "$only_docker"
wait "$other" || fail "the second of two starts at once failed"
wob "$first" "$only_docker"
builds 1 "it built the same code again"
echo two >"$SOURCE"
wob "wob two in $TMP/docker [test] [two words]" "$only_docker"
builds 2 "it did not build the new code"
echo one >"$SOURCE"
wob "$first" "$only_docker"
builds 2 "it built an old version again"
wob "cargo [run] [--quiet] [--manifest-path] [$TMP/root/Cargo.toml] [--package] [wob] [--] [test] [two words]" \
    "$TMP/rust:$only_docker"
said="$(PATH="$TMP/rust:$only_docker" "$TMP/root/tools/cargo.sh" test 'two words')"
[ "$said" = "cargo [test] [two words]" ] || fail "tools/cargo.sh did not use the Rust of this computer: $said"
grep -q "^$(sed -n 's/ AS rust$//p' "$TMP/root/tools/check/Dockerfile")$" "$LAB/image" || fail "it uses another Rust than the code checks"
echo broken >"$SOURCE"
for _ in 1 2; do
    ! PATH="$only_docker" "$TMP/root/tools/wob" >"$TMP/log" 2>&1 || fail "it started a program that did not build"
done
echo three >"$SOURCE"
! PATH="$TMP/bin" "$TMP/root/tools/wob" >"$TMP/log" 2>&1 || fail "it worked without Rust and Docker"
grep -q 'needs Docker .* or Rust' "$TMP/log" || fail "it did not say what is missing"
echo "PASS: tools/wob needs Rust or Docker, not both"
