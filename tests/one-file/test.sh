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
New-Item -ItemType Directory /tmp/lab/before, /tmp/lab/before/old | Out-Null
& /tmp/t/job/run-tests.ps1 /tmp/t
PS
for file in "$ROOT"/tools/lab/guest/*.ps1; do sed 's|C:\\lab\\|/tmp/lab/|g; s|C:\\lab|/tmp/lab|g' "$file" >"$TMP/job/${file##*/}"; done

names=()
# try NAME: makes a test of what comes in.
try() {
    mkdir "$TMP/job/$1"
    cat >"$TMP/job/$1/test.ps1"
    echo "$1 7" >>"$TMP/job/plan.txt"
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

try wrong <<<'function Change { One } function One { Pass "one" } function Chek { Fail "two" }'
try global <<<'function Change { Pass "one" } function global:Check { Fail "two" }'
try word <<<'function Change { Pass "one"; "PASSWORD wrong" }'
try gone <<<'function Change { Pass "one"; Remove-Item /tmp/lab/before/old }'
try leaves <<<'function Change { Pass "one"; New-Item /tmp/lab/left | Out-Null }'

image="wob-check:$(sha256sum "$ROOT/tools/check/Dockerfile" | cut -c 1-12)"
docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" - <"$ROOT/tools/check/Dockerfile" >/dev/null
in_docker() { docker run --rm --network none --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$TMP:/tmp/t" "$image" "$@"; }
in_docker sh -c 'ln -s "$(command -v pwsh)" /tmp/t/bin/powershell.exe; PATH=/tmp/t/bin:$PATH exec pwsh -NoProfile -File /tmp/t/start.ps1' \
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
says wrong "FAIL nobody calls the function Chek" "START Change" "PASS one" "END Change 1 0" "DONE 0"
says global "FAIL nobody calls the function global:Check" "START Change" "PASS one" "END Change 1 0" "DONE 0"
says word "START Change" "PASS one" "NOTE PASSWORD wrong" "END Change 1 0" "DONE 0"
says gone "START Change" "PASS one" "END Change 1 0" "FAIL left behind: file /tmp/lab/before/old is gone" "DONE 1"
says leaves "START Change" "PASS one" "END Change 1 0" "FAIL left behind: file /tmp/lab/left is new" "DONE 1"
# Two starts with a power cut between them. "short" wants one cut and "long" two, and "long" stops writing too early.
for name in short long; do
    mkdir "$TMP/job/$name"
    echo 'saved 3' >"$TMP/job/$name/safe.txt"
    cat >"$TMP/job/$name/test.ps1" <<'PS'
function Change { Safe "saved $Round"; Ready; if ($Name -eq 'short') { Start-Sleep 1; exit 0 } }
function Check { Pass "$(Get-Safe) in round $Round" }
function Clean { Note 'it cleaned' }
PS
done
for round in 0 1; do
    printf '%s\n' "short 1 $round" "long 2 $round" >"$TMP/job/plan.txt"
    in_docker sh -c 'PATH=/tmp/t/bin:$PATH exec pwsh -NoProfile -File /tmp/t/start.ps1' >>"$TMP/cuts" 2>&1 ||
        die "FAIL: round $round did not run: $(cat "$TMP/cuts")"
done
mv "$TMP/cuts" "$TMP/said"
says short "START Change" "SAFE saved 0" "READY" "FAIL it stopped before the power cut" \
    "START Check" "PASS saved 3 in round 1" "END Check 1 0" "START Clean" "NOTE it cleaned" "END Clean 0 0" "DONE 0"
says long "START Change" "SAFE saved 0" "READY" "END Change 0 0" "FAIL it stopped before the power cut" \
    "START Check" "PASS saved 3 in round 1" "END Check 1 0" "START Change" "SAFE saved 1" "READY" "END Change 0 0" \
    "FAIL it stopped before the power cut"
# Nothing at all in the list means that Windows could not be read.
if ! empty="$(in_docker pwsh -NoProfile -Command '. /tmp/t/job/state.ps1; Get-State none' 2>&1)" &&
    [[ "$empty" == *"the state of Windows is empty"* ]]; then echo "PASS empty"; else
    echo "FAIL empty said: $empty"
    failed=1
fi
[ "$failed" = 0 ] || die "FAIL: a test told something else"
echo "PASS: ${#names[@]} small tests, and two that share a power cut"
