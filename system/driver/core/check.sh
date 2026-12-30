#!/usr/bin/env bash
# Checks the finished Rust library before it goes into the driver.
# Usage: core/check.sh LIBRARY     (build.sh runs it in its container)
set -euo pipefail
library="$1"
TMP="$(mktemp -d)"
trap 'rm -rf "${TMP:?}"' EXIT
die() { echo "error: $*" >&2; exit 1; }

# A panic would stop Windows.
x86_64-w64-mingw32-nm "$library" >"$TMP/names" 2>/dev/null
grep -q ' T core_check_block$' "$TMP/names" || die "the core has no core_check_block"
! grep -iE 'panic|unwrap_failed|expect_failed' "$TMP/names" || die "the core can panic, see the names above"

# Kernel code may use the SSE registers, but not the wider ones (AVX, whose instructions start with a v), and not the
# older x87 (whose instructions start with an f) and MMX: https://learn.microsoft.com/windows-hardware/drivers/kernel/using-floating-point-or-mmx-in-a-wdm-driver
# Only our own code is looked at. The rest of the library is the compiler's: build.sh checks that the driver has none of it.
(cd "$TMP" && x86_64-w64-mingw32-ar x "$(realpath "$library")")
x86_64-w64-mingw32-objdump -d --no-show-raw-insn "$TMP"/driver_core-*.o >"$TMP/code"
grep -q '<core_check_block>:' "$TMP/code" || die "the code of the core was not found"
! grep -E '^ *[0-9a-f]+:\s+[fv][a-z0-9]+|%[yz]mm|%mm[0-7]|%st' "$TMP/code" || die "the core uses registers that a driver may not use"
