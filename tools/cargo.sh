#!/usr/bin/env bash
# Runs cargo on this project. Without Rust on this computer, it runs in Docker.
# Usage: tools/cargo.sh ARG...     such as: tools/cargo.sh test -p wob
set -euo pipefail
. "$(dirname "$0")/lab/env.sh"
cd "$ROOT"
! command -v cargo >/dev/null || exec cargo "$@"
command -v docker >/dev/null || die "this needs Docker (https://docs.docker.com/get-docker/) or Rust (https://rustup.rs)"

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

# All checkouts share the downloads. Each has its own builds, because cargo only compares the dates of the files, and
# would take the older code of another checkout for this one. They leave out what only a debugger and a faster second build
# need: with that, they are over three times as large.
mkdir -p "$LAB/cache/cargo" target/docker
git="$(git rev-parse --path-format=absolute --git-common-dir)"
cpus="$(nproc)"
[ "$cpus" -le 6 ] || cpus=6
exec docker run --rm --init --cpus "$cpus" --memory 6g --user "$(id -u):$(id -g)" \
    -e HOME=/tmp -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR="$ROOT/target/docker" -e RUSTFLAGS="${RUSTFLAGS:-}" \
    -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_INCREMENTAL=0 \
    -v "$LAB/cache/cargo:/cargo" -v "$git:$git" -v "$ROOT:$ROOT" -w "$ROOT" "$image" cargo "$@"
