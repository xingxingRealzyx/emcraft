#!/bin/bash
# Re-run the current solver and the independent direct-grid reference.
set -euo pipefail
cd "$(dirname "$0")/../.."
d=tests/gap_wave
py="${OPENEMS_PYTHON:-python3}"
cargo build --locked --release
em="${CARGO_TARGET_DIR:-target}/release/emcraft"
[[ "$("$em" --version)" == "EMCraft 0.4.0" ]]
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
for variant in full half; do
    args=()
    if [[ "$variant" = half ]]; then
        args=(--half)
        output="$d/half"
        example="$output/project.emcraft"
    else
        output="$d"
        example=examples/gap-coupled.emcraft
    fi
    "$em" solve "$example" > "$work/solver.json"
    for div in 2 4; do
        "$py" "$d/reference.py" "$work/$variant$div" --div "$div" ${args[@]+"${args[@]}"}
    done
    for div in 2 4; do
        cp "$work/$variant$div/sweep.csv" "$output/ref$div.csv"
        cp "$work/$variant$div/model.json" "$output/ref$div.json"
    done
    cp "$work/solver.json" "$output/v04.json"
    "$py" "$d/evaluate.py" ${args[@]+"${args[@]}"}
done
