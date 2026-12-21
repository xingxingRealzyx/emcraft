"""Offline integrity checks using only Python's standard library. No field solves."""

import cmath
import csv
import hashlib
import json
import math
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.dont_write_bytecode = True


def read(file):
    with file.open() as f:
        rows = csv.reader(f)
        next(rows)
        return [tuple(map(float, row)) for row in rows]


def close(a, b):
    if not math.isclose(a, b, rel_tol=1e-7, abs_tol=1e-7):
        raise ValueError(f"Inconsistent values {a} and {b}")


def check(label, path):
    m = json.loads((path / "metrics.json").read_text())
    original = ROOT / "examples" / m["input"]
    p = json.loads(original.read_text())
    assert hashlib.sha256(original.read_bytes()).hexdigest() == m["sha256"]
    assert (
        f"{m['xml_sha256']}  {label}/model.xml"
        in (HERE / "models.sha256").read_text().splitlines()
    )
    assert m["openEMS"] == "0.37.0" and m["CSXCAD"] == "0.8.0"
    assert m["target_mhz"] == p["target_mhz"]
    z0 = p["z0_ohm"]
    sweep = read(path / "sweep.csv")
    trace = read(path / "trace.csv")
    assert len(sweep) == p["points"] and m["steps"] < m["step_limit"]
    # The voltage and H-contour current are not simultaneous samples.
    # Check both clocks, then recompute the spectrum at the original times.
    dtv = trace[1][0] - trace[0][0]
    dti = trace[1][2] - trace[0][2]
    for n, (tv, _, current_time, _) in enumerate(trace):
        close(tv / dtv, n)
        # openEMS probe files round times to 12 significant digits.
        assert abs((current_time - tv) / m["dt_s"] - 0.5) < 1e-6
    width = read(path / "width.csv") if "width_average_vs_center" in m else None
    deviations = []
    for j, (mhz, db, r, x, re, im) in enumerate(sweep):
        close(
            mhz,
            p["start_mhz"] + j * (p["stop_mhz"] - p["start_mhz"]) / (p["points"] - 1),
        )
        s = -1j * math.tau * 1e6 * mhz
        u = dtv * sum(v * cmath.exp(s * t) for t, v, _, _ in trace)
        i = dti * sum(a * cmath.exp(s * t) for _, _, t, a in trace)
        gamma = (u - z0 * i) / (u + z0 * i)
        close(abs(gamma - complex(re, im)), 0)
        close(abs(u / i - complex(r, x)), 0)
        close(20 * math.log10(abs(gamma)), db)
        if width:
            edges = dtv * sum(
                (left + right) * cmath.exp(s * t) for t, left, right in width
            )
            mean = (edges + 2 * u) / 4
            weighted = (mean - z0 * i) / (mean + z0 * i)
            delta = 20 * math.log10(abs(weighted) / abs(gamma))
            deviations.append(abs(delta))
            if mhz == p["target_mhz"]:
                close(delta, m["width_average_vs_center"]["target_s11_delta_db"])
        if mhz == p["target_mhz"]:
            close(db, m["s11_db"])
            close(1 - abs(gamma) ** 2, m["accepted_w"])
    if width:
        close(max(deviations), m["width_average_vs_center"]["max_s11_delta_db"])
    fmin, minimum, *_ = min(sweep, key=lambda row: row[1])
    close(fmin, m["min_mhz"])
    close(minimum, m["min_db"])
    close(sum(m["flux_faces_w"]), m["radiated_w"])
    close(m["radiation_efficiency"], m["radiated_w"] / m["accepted_w"])
    close(m["total_efficiency"], m["radiated_w"] / m["forward_w"])
    assert 0 < m["total_efficiency"] <= m["radiation_efficiency"] <= 1
    pattern = read(path / "pattern.csv")
    assert len(pattern) == 37 * 72
    if label.startswith("patch"):
        grid = {(t, p): norm for t, p, norm, *_ in pattern}
        mirror = max(abs(u - grid[t, -f % 360]) for (t, f), u in grid.items())
        print(label, "max |P(theta,phi)-P(theta,-phi)|", mirror)
    peak = max(row[3] for row in pattern)
    close(peak, m["directivity_dbi"])
    close(max(row[4] for row in pattern), m["gain_dbi"])
    close(max(row[5] for row in pattern), m["realized_gain_dbi"])
    sphere = 0
    for j, (theta, phi, norm, d, g, rg) in enumerate(pattern):
        assert theta == 5 * (j // 72) and phi == 5 * (j % 72)
        close(norm, 10 ** ((d - peak) / 10))
        close(10 ** ((g - d) / 10), m["radiation_efficiency"])
        close(10 ** ((rg - d) / 10), m["total_efficiency"])
        sphere += (
            10 ** (rg / 10)
            * math.sin(math.radians(theta))
            * math.radians(5) ** 2
            / (4 * math.pi)
        )
    close(sphere, m["sphere_integral_w"])
    close(sphere / m["radiated_w"] - 1, m["sphere_minus_flux_fraction"])
    print(
        label,
        len(sweep),
        "frequencies,",
        len(pattern),
        "directions, flux mismatch",
        f"{m['sphere_minus_flux_fraction']:.4%}",
    )
    return [row[1] for row in sweep]


def main():
    work = Path(sys.argv[1]) if len(sys.argv) > 1 else None
    patch = check("patch", work / "patch" if work else HERE)
    refined = check(
        "patch-refined", work / "patch-refined" if work else HERE / "refined"
    )
    print(
        "Patch max absolute change (dB)",
        max(abs(a - b) for a, b in zip(patch, refined)),
    )


if __name__ == "__main__":
    main()
