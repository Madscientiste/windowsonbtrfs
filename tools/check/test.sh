#!/usr/bin/env bash
# Tests the checks: each one must refuse bad code, and all of them must accept good code.
# Usage: tools/check/test.sh     (about a minute, in a throwaway copy of the repository)
# shellcheck disable=SC2016  # The bad code has to stay as it is written.
set -euo pipefail
. "$(dirname "$0")/../lab/env.sh"
export LAB
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
REPO="$TMP/repo"
git clone -q --shared "$ROOT" "$REPO"
(cd "$ROOT" && git ls-files -z -co --exclude-standard | tar -c --null --ignore-failed-read -T - 2>/dev/null) | tar -x -C "$REPO"
# What Cargo built before saves half a minute.
mkdir -p "$REPO/target"
[ ! -d "$ROOT/target/check" ] || cp -a --reflink=auto "$ROOT/target/check" "$REPO/target/"
cd "$REPO"
stage() { git add apps crates system tests tools .githooks .clang-format .editorconfig .shellcheckrc rustfmt.toml CONTRIBUTING.md README.md; }
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@localhost GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@localhost
commit() { stage && git commit -q --allow-empty -m "$1"; }
commit start
# A person's settings can change what Git prints.
git config diff.noprefix true && git config diff.interHunkContext 9

failed=0
# check NAME EXIT_CODE [ARGUMENT]: runs the checks, and keeps what they say in $TMP/said.
check() {
    local code=0
    tools/check/check.sh "${@:3}" >"$TMP/said" 2>&1 || code=$?
    if [ "$code" = "$2" ]; then echo "PASS $1"; else
        echo "FAIL $1: it ended with $code, not $2"
        cat "$TMP/said"
        failed=1
    fi
}
says() {
    if grep -qE -- "$2" "$TMP/said"; then echo "PASS $1"; else
        echo "FAIL $1: no line like '$2'"
        failed=1
    fi
}

function_named() { echo "int $1(int a) {" && for i in $(seq 30); do echo "    a = $1_$i(a, $i);"; done && echo '    return a;' && echo '}'; }

mkdir -p tests/good apps/wob/src/ui
printf '#!/usr/bin/env bash\necho "$1"\n' >tests/good/good.sh
echo 'Get-ChildItem C:\ | ForEach-Object { $_.Name }' >tests/good/good.ps1
printf 'void f(void) {\n    try {\n        g();\n    } except (EXCEPTION_EXECUTE_HANDLER) {\n        h();\n    }\n}\n' >tests/good/seh.c
printf 'void f() {\n    try {\n        g();\n    } catch (int e) {\n        h(e);\n    }\n}\n' >tests/good/good.cpp
seq -f 'print(%g)' 500 >tests/good/500.py
old_long="$(grep -m1 'lines=[0-9]*$' tools/check/baseline.txt | cut -f 1)"
ln -s "../../$old_long" "tests/good/link.${old_long##*.}"
echo '// good' >>apps/wob/src/ui/mod.rs
stage
check "good code" 0
commit good

# The first check has built the image.
IMAGE="wob-check:$(sha256sum tools/check/Dockerfile | cut -c 1-12)"
docker run --rm --network none --user "$(id -u):$(id -g)" -v "$REPO:/repo:ro" -w /repo "$IMAGE" \
    ast-grep test --skip-snapshot-tests >"$TMP/said" 2>&1 || true
says "the examples of the rules" '^test result: ok. 3 passed'

printf '\n' >>"$old_long"
printf '%s' "$(seq -f 'print(%g)' 501)" >tests/good/501.py
seq -f 'f(%g);' 501 | tee tests/good/501.js tests/good/501.hpp >/dev/null
{ echo '#!/bin/sh' && seq -f 'echo %g' 500; } >tests/good/long-script
printf '#!/usr/bin/env bash\nif true; then\n  echo $1\nfi\n' >tests/good/bad.sh
echo '$a = $null ?? 1; gci $a' >tests/good/bad.ps1
echo 'if ($a { 1' >tests/good/broken.ps1
accent=$'\303\251'
echo 'gci' >"tests/good/${accent}[1].ps1"
printf 'int old( int a );\n' | tee tests/good/bad.c >"tests/good/n${accent}.c"
function_named "copy" | tee tests/good/copy-one.c tests/good/copy-two.cpp >tests/good/copy-three.h
printf 'fn  shout() -> i32 {\n    println!("x");\n    return 1;\n}\n' >>apps/wob/src/main.rs
printf 'void f(void* t) {\n    auto entry = (IMAGE_IMPORT_DESCRIPTOR*)t;\n}\n' >system/bootloader/src/start/second.cpp
mkdir system/driver/src/new-folder
printf 'void f(void) {\n    write_data_phys(dev, address, data, length);\n}\n' >system/driver/src/new-folder/writes.c
stage
check "bad code" 1
for file in 501.py 501.js 501.hpp long-script; do says "a new long file, $file" "^tests/good/$file: lines is 501, at most 500"; done
says "an old long file that grows" "^$old_long: lines is"
says "the way out of a long file" 'split the file, or raise'
says "shfmt" '^tests/good/bad.sh: shfmt is'
says "shellcheck" 'SC2086'
says "PSScriptAnalyzer" 'PSAvoidUsingCmdletAliases'
says "PowerShell 5.1" 'PSUseCompatibleSyntax|ParseError'
says "a PowerShell script that can't be read" "Missing closing '\)'"
says "a PowerShell file with brackets in its name" "^tests/good/${accent}\[1\].ps1: powershell is"
says "clang-format" '^tests/good/bad.c: clang-format is'
says "a C file with an accent in its name" "^tests/good/n${accent}.c: clang-format is"
for file in one.c two.cpp three.h; do says "a copy, $file" "^tests/good/copy-$file: copied-lines is"; done
says "the way out of a copy" 'raise both files'
says "rustfmt" '^apps/wob/src/main.rs: rustfmt is'
says "clippy" 'unneeded `return`'
says "wob prints outside its screens" '^apps/wob/src/main.rs: rules is'
says "a second reader of the import table" '^system/bootloader/src/start/second.cpp: rules is'
says "a new place that writes to the disk" '^system/driver/src/new-folder/writes.c: rules is'
git reset -q --hard

printf '#!/usr/bin/env bash\necho $1\n' >tests/good/half.sh
stage
printf '#!/usr/bin/env bash\necho "$1"\n' >tests/good/half.sh
check "bad code that is staged, and good since" 1
stage
printf '#!/usr/bin/env bash\necho $1\n' >tests/good/half.sh
check "good code that is staged, and bad since" 0
git reset -q --hard

printf '\n' >>"$old_long"
check "update refuses a higher count" 1 update
git diff --quiet -- tools/check/baseline.txt || { echo "FAIL update changed the baseline" && failed=1; }
git reset -q --hard
sed -i '$d' "$old_long"
check "update takes a lower count" 0 update
if git diff --quiet -- tools/check/baseline.txt; then echo "FAIL update did not write the lower count" && failed=1; fi
commit lower
printf '\n' >>"$old_long"
stage
check "a count can't go back up" 1
git reset -q --hard

# A tool that can't work must never look like clean code.
printf '\n[dependencies.not-in-the-lock]\nversion = "1"\n' >>apps/resize/Cargo.toml
echo 'not_an_option = 3' >>rustfmt.toml
echo '@@' >>.shellcheckrc
echo '# good' | tee -a tests/good/good.sh >>tests/good/good.ps1
echo 'IndentWidth: x' >>.clang-format
echo '// good' | tee -a tests/good/good.cpp >>apps/wob/src/ui/mod.rs
echo '@{ Severity = 1' >tools/check/powershell.psd1
echo '{' >tools/check/jscpd.json
echo 'no-tab lines=501' >>tools/check/baseline.txt
echo 'files: [' >>tools/check/rules/wob-output.yml
stage
check "broken settings" 2
for tool in clippy rustfmt shellcheck clang-format powershell copied-lines rules tools/check/baseline.txt; do says "broken settings of $tool" "^error: $tool"; done
git reset -q --hard
git rm -q crates/disk/src/gpt.rs
check "a commit that only deletes a Rust file" 1
says "a commit that only deletes a Rust file, the reason" 'file not found for module `gpt`'
git reset -q --hard

mkdir -p system/driver/core/src crates/in-driver/src
printf '[package]\nname = "driver-core"\nedition = "2024"\n[workspace]\n[lib]\ncrate-type = ["staticlib"]\ntest = false\n[dependencies]\nin-driver = { path = "../../../crates/in-driver" }\n[profile.release]\npanic = "abort"\n' >system/driver/core/Cargo.toml
printf '#![no_std]\npub use in_driver::first;\npub fn second(list: &[u8]) -> u8 {\n    list[1]\n}\n\n#[panic_handler]\nfn panic(_: &core::panic::PanicInfo) -> ! {\n    loop {}\n}\n' >system/driver/core/src/lib.rs
printf '[package]\nname = "in-driver"\nedition = "2024"\n[workspace]\n' >crates/in-driver/Cargo.toml
printf '#![no_std]\npub fn first(list: &[u8]) -> u8 {\n    list[0] + *list.last().unwrap()\n}\n' >crates/in-driver/src/lib.rs
docker run --rm --network none --user "$(id -u):$(id -g)" -e CARGO_HOME=/tmp -v "$REPO:/repo" -w /repo "$IMAGE" \
    bash -c 'for crate in crates/in-driver system/driver/core; do cargo generate-lockfile --quiet --manifest-path "$crate/Cargo.toml"; done'
stage
check "a panic in the driver" 1
for file in system/driver/core crates/in-driver; do says "a panic in the driver, the file in $file" "^$file/src/lib.rs: clippy is"; done
says "indexing in the driver" '^    line 3: indexing may panic'
says "unwrap in the driver" '`unwrap\(\)`'
sed -i 1d crates/in-driver/src/lib.rs
sed -i 's/list\[0\].*/list.len() as u8/' crates/in-driver/src/lib.rs
stage
check "std in the driver" 1
says "std in the driver, the reason" 'panic_impl'
git reset -q --hard

mkdir "$TMP/bin" "$TMP/hooks"
printf '#!/bin/sh\necho 2\n' >"$TMP/bin/nproc"
printf '#!/bin/sh\necho "$@" >>"%s/docker"\nPATH="%s" exec docker "$@"\n' "$TMP" "$PATH" >"$TMP/bin/docker"
chmod +x "$TMP/bin/"*
echo x >>README.md
stage
PATH="$TMP/bin:$PATH" check "a computer with 2 threads" 0
cp "$TMP/docker" "$TMP/said"
says "a computer with 2 threads, the limit" '^run .*--cpus 2 '
git reset -q --hard

# Faults that others made before: a copy, and C in another style.
function_named "older" | tee tests/good/older.c >tests/good/older.h
printf 'int old( int a );\nint b;\n' >tests/good/old.c
commit old
sed -i -e '1i int a;' -e '$a int c;' tests/good/old.c
stage
check "a commit answers for its own files, and for its own lines of C" 0
check "--all answers for every file" 1 --all
says "--all answers for every file, the reason" '^tests/good/older.c: copied-lines is'
commit new
main="$(git rev-parse HEAD)"
git switch -q -c side HEAD~2
echo 'int side;' >tests/good/side.c
commit side
git merge -q --no-commit --no-ff "$main"
check "a merge that brings in the C of others" 0
printf 'int mine( int a );\n' >>tests/good/side.c
stage
check "a merge with new bad C" 1
says "a merge with new bad C, the reason" '^tests/good/side.c: clang-format is'
git reset -q --hard

# The hooks that a person has for all repositories.
export GIT_CONFIG_GLOBAL="$TMP/gitconfig"
git config --global core.hooksPath "$TMP/hooks"
git config core.hooksPath .githooks
printf '#!/bin/sh\necho "global $(basename "$0")"\n! grep -q refuse "${1:-/dev/null}"\n' | tee "$TMP/hooks/pre-commit" >"$TMP/hooks/commit-msg"
chmod +x "$TMP/hooks/"*
hook() {
    echo x >>README.md
    git add README.md
    if timeout 60 git commit -m "$1" >"$TMP/said" 2>&1; then echo "it was committed" >>"$TMP/said"; else echo "it was refused" >>"$TMP/said"; fi
}
hook "good"
says "the global pre-commit runs" '^global pre-commit'
says "our own checks run after it" '^PASS: 1 files'
says "the global commit-msg runs" '^global commit-msg'
says "a good commit passes both" '^it was committed'
hook "refuse this"
says "the global commit-msg can refuse" '^it was refused'
git config --global core.hooksPath .githooks
hook "a loop"
says "global hooks that are ours don't start a loop" '^it was committed'

[ "$failed" = 0 ] || die "a check does not do its work"
echo "PASS: all"
