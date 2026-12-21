#!/bin/bash
# Runs in a new external directory, preserving the archived reference files.
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${1:?Supply an unused output directory}"
: "${OPENEMS_PYTHON:?Set OPENEMS_PYTHON to the isolated openEMS Python executable}"
mkdir "$1"
work=$(cd "$1" && pwd -P)
export OPENBLAS_NUM_THREADS=1 VECLIB_MAXIMUM_THREADS=1 OMP_NUM_THREADS=1
run_reference() {
    local label=$1
    shift
    "$OPENEMS_PYTHON" -B tests/patch_openems/reference.py "$@" "$work/$label" 2>&1 | tee "$work/$label.log"
}
run_reference patch patch
run_reference patch-refined patch --refined
model_hashes="$PWD/tests/patch_openems/models.sha256"
(cd "$work" && shasum -a 256 -c "$model_hashes")
"$OPENEMS_PYTHON" -B tests/patch_openems/verify.py "$work"
