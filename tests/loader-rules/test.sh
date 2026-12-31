#!/usr/bin/env bash
# Checks the boot loader's rules for Secure Boot that need no Windows disk, on Linux:
# which start options pass, which signers count, a second signature inside the first one,
# the build's check of the driver certificate, long names in messages, when Windows is told about Secure Boot,
# and whose systems the menu shows.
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
accepts="$ROOT/system/bootloader/src/signatures/keys/check-driver-cert.sh"
"$accepts" "$FIXTURES/code-use.pem" || fail "a good certificate was refused"
for bad in "$FIXTURES/server-use.pem" "$FIXTURES/no-use.pem" "$TMP/curve.pem" "$TMP/small.pem" "$TMP/sha1.pem" \
    "$TMP/mixed/b.der"; do
    ! "$accepts" "$bad" 2>"$TMP/why.txt" || fail "the build would accept $bad"
    sed 's/^.*: /  refused: /' "$TMP/why.txt"
done

echo "A 250-letter name stays inside the 255 bytes of a message."
sed -n '/^char\* stpcpy_utf16(/,/^}/p' "$ROOT/system/bootloader/src/misc.cpp" >"$TMP/stpcpy_utf16.inc"
[ -s "$TMP/stpcpy_utf16.inc" ] || fail "stpcpy_utf16 is no longer in misc.cpp"
# -fshort-wchar: a wide letter has 16 bits in the loader.
g++ -g -fshort-wchar -fsanitize=address,undefined "-I$TMP" "$HERE/names.cpp" -o "$TMP/names"
"$TMP/names" >"$TMP/names.txt" 2>"$TMP/names-error.txt" ||
    { head -5 "$TMP/names-error.txt" >&2; fail "a long name wrote past its message"; }

echo "What Windows is told about Secure Boot."
EFI="$LAB/cache/gnu-efi-4.0.4/inc"
# build NAME: builds a test program with a header of the loader.
build() {
    g++ -g -std=c++20 -fshort-wchar -w -fsanitize=address,undefined "-D__stdcall=__attribute__((ms_abi))" -isystem "$EFI" -isystem "$EFI/x86_64" \
        -include "$HERE/../loader-memory/stubs/prelude.h" "-I$HERE/../loader-memory/stubs" "-I$ROOT/system/bootloader/src" "$HERE/$1.cpp" -o "$TMP/$1"
}
build state
"$TMP/state" || fail "Windows would be told about Secure Boot at the wrong time"

echo "What Windows is told about the computer."
build smbios
"$TMP/smbios" || fail "Windows would get a wrong table about the computer"

echo "Who made a system in the menu."
gcc -g -c -fsanitize=address,undefined "$ROOT/system/bootloader/src/btrfs/owner.c" -o "$TMP/owner.o"
g++ -g -std=c++20 -fsanitize=address,undefined "-I$ROOT/system/bootloader/src" "$HERE/owner.cpp" "$TMP/owner.o" -o "$TMP/owner"
"$TMP/owner" || fail "the menu would show a system of the wrong user, or hide a good one"

echo "An older loader and a new btrfs.efi agree on the list of snapshots."
cmp <(sed 1,16d "$ROOT/system/bootloader/src/quibbleproto.h") <(sed 1,16d "$ROOT/system/bootloader/src/btrfs/quibbleproto.h") ||
    fail "the two copies of quibbleproto.h differ"
build subvols
"$TMP/subvols" || fail "an older loader would show snapshots without their names"
echo PASS
