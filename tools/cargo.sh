#!/usr/bin/env bash
# Runs cargo on this project. Without Rust on this computer, it runs in Docker.
# Usage: tools/cargo.sh ARG...     such as: tools/cargo.sh test -p wob
set -euo pipefail
. "$(dirname "$0")/lab/env.sh"
cd "$ROOT"
! command -v cargo >/dev/null || exec cargo "$@"
command -v docker >/dev/null || die "this needs Rust (https://rustup.rs) or Docker (https://docs.docker.com/engine/install)"

# The same Rust as the code checks have.
rust="$(sed -n 's/^FROM \(rust:[^ ]*\) AS rust$/\1/p' tools/check/Dockerfile)"
image="wob-cargo:$(sha256sum <<<"$rust" | cut -c 1-12)"
make_image() {
    ! docker image inspect "$image" >/dev/null 2>&1 || return 0
    echo "Getting Rust for Docker, once" >&2
    # The tests of wob use Git and Python.
    docker build -q -t "$image" - >/dev/null <<D
FROM $rust
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends git python3 && rustup component add rustfmt clippy
D
}
one_at_a_time wob-cargo make_image

# Each checkout keeps its own path in there. Cargo would otherwise take the build of another one for its own.
cache="$LAB/cache/cargo"
mkdir -p "$cache"/{home,target}
git="$(git rev-parse --path-format=absolute --git-common-dir)"
cpus="$(nproc)"
[ "$cpus" -le 6 ] || cpus=6
exec docker run --rm --init --cpus "$cpus" --memory 6g --user "$(id -u):$(id -g)" \
    -e HOME=/tmp -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/target -e RUSTFLAGS="${RUSTFLAGS:-}" \
    -v "$cache/home:/cargo" -v "$cache/target:/target" -v "$git:$git" -v "$ROOT:$ROOT" -w "$ROOT" "$image" cargo "$@"
