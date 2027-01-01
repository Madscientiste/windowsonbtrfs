#!/usr/bin/env bash
# Prints the name that the branch dev of the real project has in this clone. In a fork, origin is somebody's own copy of
# the project, and its dev can be weeks old.
# Usage: tools/dev.sh [--fetch]
#   --fetch: gets its newest commits first. Without a remote for the real project, they go to refs/wob/dev
set -euo pipefail
cd "$(dirname "$0")/.."
project=Madscientiste/windowsonbtrfs
from="https://github.com/$project.git" ref=refs/wob/dev name=refs/wob/dev
shopt -s nocasematch
while read -r remote address; do
    if [[ "$address" =~ [:/]"$project"(\.git)?/?$ ]]; then
        remote="${remote#remote.}"
        from="${remote%.url}"
        name="$from/dev" ref="refs/remotes/$from/dev"
        break
    fi
done < <(git config --get-regexp '^remote\..*\.url$')
[ "${1:-}" != --fetch ] || git fetch -q --no-tags "$from" "+refs/heads/dev:$ref"
# Nobody got it yet.
git rev-parse -q --verify "$ref" >/dev/null || name=origin/dev
echo "$name"
