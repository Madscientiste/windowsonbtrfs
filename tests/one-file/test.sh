#!/usr/bin/env bash
# Runs small tests with tools/lab/guest/run-tests.ps1 in PowerShell on Linux, and checks what each one tells the host.
# Usage: tests/one-file/test.sh
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/job" "$TMP/bin"

# A stand-in for the serial port writes to the screen.
cat >"$TMP/start.ps1" <<'PS'
$port = New-Module -AsCustomObject { function Open {} function Close {} function Write($text) { [Console]::Out.Write($text) } }
function New-Object { if ("$args" -like '*SerialPort*') { $port } else { Microsoft.PowerShell.Utility\New-Object @args } }
New-Item -ItemType Directory /tmp/lab/before | Out-Null
& /tmp/t/job/run-tests.ps1 /tmp/t
PS
for file in "$ROOT"/tools/lab/guest/*.ps1; do sed 's|C:\\lab\\|/tmp/lab/|g; s|C:\\lab|/tmp/lab|g' "$file" >"$TMP/job/${file##*/}"; done

names=()
# try NAME: makes a test of what comes in.
try() {
    mkdir "$TMP/job/$1"
    cat >"$TMP/job/$1/test.ps1"
    echo "$1 7 1" >>"$TMP/job/plan.txt"
    names+=("$1")
}
try good <<<'function Change { Pass "one"; Must "two" { 1 } }'
try colon <<<'function Change { Pass "one"; Write-Host "FAIL: two" }'
try spaces <<<'function Change { Pass "one"; Write-Host "  FAILED two" }'
try lines <<<'function Change { "PASS one`nFAIL two" }'
try throws <<<'function Change { throw "two" } function Check { Pass "it looked" } function Clean { Note "it cleaned" }'
try dies <<<'function Change { Pass "one"; exit 0 }'
try indented <<<'function Change { Pass "one" }
    function  Check { Fail "two" }'

try leaves <<<'function Change { Pass "one"; New-Item /tmp/lab/left | Out-Null }'

image="wob-check:$(sha256sum "$ROOT/tools/check/Dockerfile" | cut -c 1-12)"
docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" - <"$ROOT/tools/check/Dockerfile" >/dev/null
docker run --rm --network none --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$TMP:/tmp/t" "$image" \
    sh -c 'ln -s "$(command -v pwsh)" /tmp/t/bin/powershell.exe; PATH=/tmp/t/bin:$PATH exec pwsh -NoProfile -File /tmp/t/start.ps1' \
    >"$TMP/said" 2>&1 || die "FAIL: the tests did not run: $(cat "$TMP/said")"

failed=0
# says NAME LINE...: the test tells exactly these lines, after its number.
says() {
    local name="$1" said
    said="$(sed -n "s/^WOB [0-9]* $name //p" "$TMP/said")"
    if [ "$said" = "$(printf '%s\n' "${@:2}")" ]; then echo "PASS $name"; else
        echo "FAIL $name said:"
        echo "$said"
        failed=1
    fi
}
says good "START Change" "PASS one" "PASS two" "END Change 2 0" "DONE 0"
says colon "START Change" "PASS one" "FAIL: two" "END Change 1 0" "DONE 0"
says spaces "START Change" "PASS one" "FAILED two" "END Change 1 0" "DONE 0"
says lines "START Change" "PASS one" "FAIL two" "END Change 1 1" "DONE 0"
says throws "START Change" "FAIL Change stopped: two" "END Change 0 1" "START Check" "PASS it looked" "END Check 1 0" \
    "START Clean" "NOTE it cleaned" "END Clean 0 0" "DONE 0"
says dies "START Change" "PASS one" "DONE 0"
says indented "START Change" "PASS one" "END Change 1 0" "START Check" "FAIL two" "END Check 0 1" "DONE 0"
says leaves "START Change" "PASS one" "END Change 1 0" "FAIL left behind: file /tmp/lab/left is new" "DONE 1"
[ "$failed" = 0 ] || die "FAIL: a test told something else"
echo "PASS: ${#names[@]} small tests"
