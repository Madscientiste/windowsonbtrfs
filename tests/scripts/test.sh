#!/usr/bin/env bash
# Checks that each Bash and Python script can be read, without running it.
# Usage: tests/scripts/test.sh
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
cd "$ROOT"
count=0 failed=0
while read -r file; do
    case "$file" in
        *.sh) bash -n "$file" || failed=1 ;;
        *.py) python3 -I -c 'import ast, sys; ast.parse(open(sys.argv[1]).read(), sys.argv[1])' "$file" || failed=1 ;;
    esac
    count=$((count + 1))
done < <(git ls-files '*.sh' '*.py')
[ "$failed" = 0 ] || die "FAIL: a script has a syntax error"
echo "PASS: $count scripts"
