#!/bin/bash
# From repository root. With no arguments only postprocess archived data.
set -euo pipefail
cd "$(dirname "$0")/../.."
export PYTHONDONTWRITEBYTECODE=1
py="${PYTHON:-python3}"
d=tests/professional
shasum -a 256 -c "$d"/{inputs,extension}.sha256
"$py" "$d/openems/verify.py"
"$py" tests/patch_openems/verify.py
cargo build --release --offline --locked
tool="${CARGO_TARGET_DIR:-target}/release/emcraft"
case "${1:-verify}" in
  verify)
    shasum -a 256 -c "$d/results.sha256"
    "$py" "$d/evaluate.py" --tool "$tool"
    "$py" "$d/evaluate.py" --tool "$tool" --extended
    "$py" "$d/window.py" --verify
    ;;
  solve|extended)
    work=$(mktemp -d)
    printf 'Working directory %s\n' "$work"
    flags=()
    cases=(patch pifa slot strip meander laminated)
    if [[ $1 == solve ]]; then
      "$py" "$d/projects.py" "$work/cases"
      "$tool" solve examples/dipole.emcraft >"$work/dipole.json"
    else
      "$py" "$d/extension.py" "$work/cases"
      flags=(--extended)
    fi
    for n in "${cases[@]}"; do
      "$tool" adaptive "$work/cases/$n.emcraft" "$work/$n" >"$work/$n.json"
    done
    "$py" "$d/evaluate.py" --tool "$tool" --from-runs "$work" --out "$work/evaluation" ${flags[@]+"${flags[@]}"}
    printf 'Results %s\n' "$work/evaluation"
    ;;
  *) echo "usage: $0 [verify|solve|extended]" >&2; exit 2 ;;
esac
