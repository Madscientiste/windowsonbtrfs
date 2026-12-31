#!/usr/bin/env bash
# Writes the checks of system/driver/ntfs-checks.toml into the folder that Windows gets, one for each Windows file that
# asks for the file system's name.
set -euo pipefail
checks="$(dirname "$0")/../../system/driver/ntfs-checks.py"
"$checks" check
"$checks" tests >"$1/checks.ps1"
