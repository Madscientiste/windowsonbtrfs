#!/usr/bin/env bash
# Checks the boot loader's rules for Secure Boot that need no Windows disk, on Linux:
# which start options pass, which signers count, a second signature inside the first one,
# the build's check of the driver certificate, and long names in messages.
# Usage: tests/loader-rules/test.sh     (after the first build of the boot loader)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
FIXTURES="$HERE/../loader-signatures/fixtures"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

"$HERE/../loader-signatures/build.sh" "$TMP"
test="$TMP/test"

echo "Start options with Secure Boot on: a word passes only when all of it is known."
# expect OPTIONS KEPT: the loader blanks the other words, and never moves one.
expect() {
    local kept
    kept="$("$test" options "$1" | sed -n 's/^kept: \[\(.*\)\]$/\1/p')"
    [ "${#kept}" = "${#1}" ] || fail "the options [$1] changed length"
    kept="$(tr -s ' ' <<<"$kept" | sed 's/^ //; s/ $//')"
    [ "$kept" = "$2" ] || fail "the options [$1] left [$kept], not [$2]"
}
expect ' TESTSIGNING' ''
expect ' X=TESTSIGNING' ''
expect $' NOGUIBOOT\tTESTSIGNING' 'NOGUIBOOT'
expect ' A=DISABLE_INTEGRITY_CHECKS' ''
expect ' CRASHDEBUG' ''
expect ' MSLOADER TESTSIGNING' 'MSLOADER'
expect ' SOSTESTSIGNING' ''
expect ' DEBUG DEBUGPORT=COM1 KERNEL=old.exe NOEXECUTE=ALWAYSOFF' ''
expect ' SUBVOL=TESTSIGNING SUBVOL= SUBVOL=11112222333344445' ''
expect ' sos SUBVOL=1a2 NORESUME safeboot:minimal BOOTLOG' 'sos SUBVOL=1a2 NORESUME safeboot:minimal BOOTLOG'

echo "A signer we trust still needs the code signing use."
mkdir "$TMP/no-catalogs"
for use in code-use server-use no-use; do
    mkdir "$TMP/$use"
    openssl x509 -in "$FIXTURES/$use.pem" -outform DER -out "$TMP/$use/signer.der"
done
# check SIGNER FILE: the loader's verdict on FILE when it trusts SIGNER only.
check() { "$test" check "$TMP/$1" "$TMP/no-catalogs" "$2"; }
check code-use "$FIXTURES/code-use.exe" >/dev/null || fail "a code signer was refused"
for use in server-use no-use; do
    ! check "$use" "$FIXTURES/$use.exe" >"$TMP/out.txt" || fail "the signer $use passed"
    grep -q 'only starts with Secure Boot off' "$TMP/out.txt" || fail "wrong advice for a signer that is not trusted"
done

echo "A program signed twice: the SHA-256 signature sits inside the SHA-1 one, and it counts."
check code-use "$FIXTURES/sha1-first.exe" >/dev/null || fail "the second signature was not read"
"$test" damage "$TMP/code-use" "$TMP/no-catalogs" "$FIXTURES/sha1-first.exe" 300 || fail "a changed copy was accepted"
cp "$FIXTURES/sha1-first.exe" "$TMP/changed.exe"
printf 'X' | dd of="$TMP/changed.exe" bs=1 seek=80 conv=notrunc status=none
! check code-use "$TMP/changed.exe" >"$TMP/out.txt" || fail "a changed copy was accepted"
grep -q 'the file was changed after it was signed' "$TMP/out.txt" || fail "a changed file was not called changed"
grep -q 'put the original file back' "$TMP/out.txt" || fail "wrong advice for a changed file"

echo "One certificate that the loader can't read does not take the others away."
# cert NAME [OPTION]...: a new certificate in $TMP/NAME.pem. Its key is thrown away.
cert() {
    openssl req -x509 -nodes -days 2 -subj "/CN=$1" "${@:2}" -keyout /dev/null -out "$TMP/$1.pem" 2>/dev/null ||
        fail "openssl could not make the certificate $1"
}
cert curve -newkey ec -pkeyopt ec_paramgen_curve:P-256 -sha256 -addext extendedKeyUsage=codeSigning
mkdir "$TMP/mixed"
openssl x509 -in "$TMP/curve.pem" -outform DER -out "$TMP/mixed/a.der"
echo "not a certificate" >"$TMP/mixed/b.der"
cp "$TMP/code-use/signer.der" "$TMP/mixed/c.der"
check mixed "$FIXTURES/code-use.exe" >/dev/null || fail "an unreadable certificate removed a good one"

echo "The build refuses a driver certificate that the loader would not accept."
cert small -newkey rsa:1024 -sha256 -addext extendedKeyUsage=codeSigning
cert sha1 -newkey rsa:2048 -sha1 -addext extendedKeyUsage=codeSigning
accepts="$ROOT/system/bootloader/keys/check-driver-cert.sh"
"$accepts" "$FIXTURES/code-use.pem" || fail "a good certificate was refused"
for bad in "$FIXTURES/server-use.pem" "$FIXTURES/no-use.pem" "$TMP/curve.pem" "$TMP/small.pem" "$TMP/sha1.pem" \
    "$TMP/mixed/b.der"; do
    ! "$accepts" "$bad" 2>"$TMP/why.txt" || fail "the build would accept $bad"
    sed 's/^.*: /  refused: /' "$TMP/why.txt"
done

echo "A 250-letter name stays inside the 255 bytes of a message."
SRC="$LAB/cache/quibble-src-pr144"
[ -d "$SRC" ] || die "no sources in $SRC: build the boot loader once first"
mkdir -p "$TMP/quibble/src"
git -C "$SRC" show HEAD:src/misc.cpp >"$TMP/quibble/src/misc.cpp"
for patch in "$ROOT"/system/bootloader/patches/*.patch; do
    ! grep -q '^+++ b/src/misc.cpp' "$patch" || (cd "$TMP/quibble" && git apply -C1 --include=src/misc.cpp "$patch")
done
sed -n '/^char\* stpcpy_utf16(/,/^}/p' "$TMP/quibble/src/misc.cpp" >"$TMP/stpcpy_utf16.inc"
[ -s "$TMP/stpcpy_utf16.inc" ] || fail "stpcpy_utf16 is no longer in Quibble's misc.cpp"
# -fshort-wchar: a wide letter has 16 bits in the loader.
g++ -g -fshort-wchar -fsanitize=address,undefined "-I$TMP" "$HERE/names.cpp" -o "$TMP/names"
"$TMP/names" >"$TMP/names.txt" 2>"$TMP/names-error.txt" ||
    { head -5 "$TMP/names-error.txt" >&2; fail "a long name wrote past its message"; }
echo PASS
