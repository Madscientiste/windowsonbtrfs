#!/usr/bin/env bash
# Runs the unit tests of our Rust code.
# Usage: tests/unit/test.sh
set -euo pipefail
"$(dirname "$0")/../../tools/cargo.sh" test --quiet --workspace
