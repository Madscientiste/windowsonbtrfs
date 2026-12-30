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
commit() { git add -A && git -c user.name=test -c user.email=test@localhost commit -q --allow-empty -m "$1"; }
commit start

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

mkdir -p tests/good apps/wob/src/ui
cat >tests/good/good.sh <<'GOOD'
#!/usr/bin/env bash
set -euo pipefail
echo "$1"
GOOD
echo 'Get-ChildItem C:\ | ForEach-Object { $_.Name }' >tests/good/good.ps1
printf 'void f(void) {\n    try {\n        g();\n    } except (EXCEPTION_EXECUTE_HANDLER) {\n        h();\n    }\n}\n' >tests/good/seh.c
printf 'void f() {\n    try {\n        g();\n    } catch (int e) {\n        h(e);\n    }\n}\n' >tests/good/good.cpp
seq -f 'print(%g)' 500 >tests/good/500.py
echo '// good' >>apps/wob/src/ui/mod.rs
git add -A
check "good code" 0
commit good

# The first check has built the image.
IMAGE="wob-check:$(sha256sum tools/check/Dockerfile | cut -c 1-12)"
docker run --rm --network none --user "$(id -u):$(id -g)" -v "$REPO:/repo:ro" -w /repo "$IMAGE" \
    ast-grep test --skip-snapshot-tests >"$TMP/said" 2>&1 || true
says "the examples of the rules" '^test result: ok. 3 passed'

old_long="$(grep -m1 'lines=[0-9]*$' tools/check/baseline.txt | cut -f 1)"
printf '\n' >>"$old_long"
seq -f 'print(%g)' 501 >tests/good/501.py
printf '#!/usr/bin/env bash\nif true; then\n  echo $1\nfi\n' >tests/good/bad.sh
echo '$a = $null ?? 1; gci $a' >tests/good/bad.ps1
echo 'if ($a { 1' >tests/good/broken.ps1
printf 'int old( int a );\n' >tests/good/bad.c
for name in one two; do
    { echo "int $name(int a) {" && for i in $(seq 30); do echo "    a = call_$i(a, $i);"; done && echo '    return a;' && echo '}'; } >"tests/good/copy-$name.c"
done
printf 'fn  shout() -> i32 {\n    println!("x");\n    return 1;\n}\n' >>apps/wob/src/main.rs
printf 'void f(void* t) {\n    auto entry = (IMAGE_IMPORT_DESCRIPTOR*)t;\n}\n' >system/bootloader/src/start/second.cpp
printf 'void f(void) {\n    write_data_phys(dev, address, data, length);\n}\n' >system/driver/src/windows/writes.c
git add -A
check "bad code" 1
says "a new long file" '^tests/good/501.py: lines is 501, at most 500'
says "an old long file that grows" "^$old_long: lines is"
says "shfmt" '^tests/good/bad.sh: shfmt is'
says "shellcheck" 'SC2086'
says "PSScriptAnalyzer" 'PSAvoidUsingCmdletAliases'
says "PowerShell 5.1" 'PSUseCompatibleSyntax|ParseError'
says "a PowerShell script that can't be read" "Missing closing '\)'"
says "clang-format" '^tests/good/bad.c: clang-format is'
says "a copy" '^tests/good/copy-one.c: copied-lines is'
says "rustfmt" '^apps/wob/src/main.rs: rustfmt is'
says "clippy" 'unneeded `return`'
says "wob prints outside its screens" '^apps/wob/src/main.rs: rules is'
says "a second reader of the import table" '^system/bootloader/src/start/second.cpp: rules is'
says "a new place that writes to the disk" '^system/driver/src/windows/writes.c: rules is'
git reset -q --hard

printf '#!/usr/bin/env bash\necho $1\n' >tests/good/half.sh
git add -A
printf '#!/usr/bin/env bash\necho "$1"\n' >tests/good/half.sh
check "bad code that is staged, and good since" 1
git add -A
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
git add -A
check "a count can't go back up" 1
git reset -q --hard

mkdir -p system/driver/core/src crates/in-driver/src
printf '[package]\nname = "driver-core"\nedition = "2024"\n[workspace]\n[lib]\ncrate-type = ["staticlib"]\ntest = false\n[dependencies]\nin-driver = { path = "../../../crates/in-driver" }\n[profile.release]\npanic = "abort"\n' >system/driver/core/Cargo.toml
printf '#![no_std]\npub use in_driver::first;\n\n#[panic_handler]\nfn panic(_: &core::panic::PanicInfo) -> ! {\n    loop {}\n}\n' >system/driver/core/src/lib.rs
printf '[package]\nname = "in-driver"\nedition = "2024"\n[workspace]\n' >crates/in-driver/Cargo.toml
printf '#![no_std]\npub fn first(list: &[u8]) -> u8 {\n    list[0] + *list.last().unwrap()\n}\n' >crates/in-driver/src/lib.rs
docker run --rm --network none --user "$(id -u):$(id -g)" -e CARGO_HOME=/tmp -v "$REPO:/repo" -w /repo "$IMAGE" \
    bash -c 'for crate in crates/in-driver system/driver/core; do cargo generate-lockfile --quiet --manifest-path "$crate/Cargo.toml"; done'
git add -A
check "a panic in the driver" 1
says "indexing in the driver" '^    line 3: indexing may panic'
says "unwrap in the driver" '`unwrap\(\)`'
sed -i 1d crates/in-driver/src/lib.rs
sed -i 's/list\[0\].*/list.len() as u8/' crates/in-driver/src/lib.rs
git add -A
check "std in the driver" 1
says "std in the driver, the reason" 'panic_impl'

[ "$failed" = 0 ] || die "a check does not do its work"
echo "PASS: all"
