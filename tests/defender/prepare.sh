#!/usr/bin/env bash
[ -z "${LATE:-}" ] || echo late >"$1/late.txt"
