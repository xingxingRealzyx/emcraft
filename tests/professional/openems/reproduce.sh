#!/bin/bash
# Run all models sequentially. Never overwrite the archived references.
set -euo pipefail
cd "$(dirname "$0")/../../.."
: "${1:?Set an unused output directory}"
: "${OPENEMS_PYTHON:?Point OPENEMS_PYTHON to the openEMS Python environment}"
mkdir "$1"
work=$(cd "$1" && pwd -P)
here="$PWD/tests/professional/openems"
export OPENBLAS_NUM_THREADS=1 VECLIB_MAXIMUM_THREADS=1 OMP_NUM_THREADS=1
shasum -a 256 -c "$here/inputs.sha256"
for name in pifa slot strip meander; do
    "$OPENEMS_PYTHON" -B "$here/simulate.py" "$name" "$work/precheck/$name" --mode setup > "$work/$name.setup.log" 2>&1
done
for name in pifa slot strip meander; do
    "$OPENEMS_PYTHON" -B "$here/simulate.py" "$name" "$work/$name" 2>&1 | tee "$work/$name.log"
    cmp "$work/precheck/$name/model.xml" "$work/$name/model.xml"
    cmp "$work/precheck/$name/PEC_dump.vtp" "$work/$name/PEC_dump.vtp"
done
"$OPENEMS_PYTHON" -B "$here/verify.py" "$work"
