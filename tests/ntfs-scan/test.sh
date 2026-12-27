#!/usr/bin/env bash
# Runs the unit tests of driver/ntfs-scan.py on small made-up files. No VM and no download.
# Usage: tests/ntfs-scan/test.sh
set -euo pipefail
. "$(dirname "$0")/../../lab/env.sh"
python3 -I "$ROOT/tests/ntfs-scan/test_scan.py"
