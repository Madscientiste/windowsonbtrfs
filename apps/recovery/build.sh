#!/usr/bin/env bash
# Build snapshot.exe, the tool that takes a snapshot from inside Windows.
# Usage: apps/recovery/build.sh OUT.exe
set -euo pipefail
x86_64-w64-mingw32-gcc -O2 -Wall -municode -static "$(dirname "$0")/snapshot.c" -o "${1:?usage: build.sh OUT.exe}" -lntdll
