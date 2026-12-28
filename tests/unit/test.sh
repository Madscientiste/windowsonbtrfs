#!/usr/bin/env bash
# Runs the unit tests of our Rust code.
# Usage: tests/unit/test.sh
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
command -v cargo >/dev/null || die "Rust is missing: https://rustup.rs"
cargo test --quiet --workspace --manifest-path "$ROOT/Cargo.toml"
