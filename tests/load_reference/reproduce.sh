#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
xcrun clang -O2 -Wall -Wextra -Werror -fobjc-arc -framework Foundation -framework Metal check.m -o "$work/check"
shader=../../src/pcb/fields.metal
shasum -a 256 "$shader" >&2
"$work/check" "$shader" > "$work/result.csv"
cp "$work/result.csv" result.csv
echo "Wrote tests/load_reference/result.csv" >&2
