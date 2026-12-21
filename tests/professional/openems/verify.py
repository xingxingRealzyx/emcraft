"""Offline reference checks using Python's standard library."""

import cmath
import csv
import hashlib
import json
import math
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE.parent))
from projects import projects


def read(path):
    with path.open() as f:
        rows = csv.reader(f)
        next(rows)
        return [tuple(map(float, r)) for r in rows]


def close(a, b):
    if not math.isclose(a, b, rel_tol=1e-7, abs_tol=1e-7):
        raise ValueError(f"Inconsistent values {a} and {b}")


def hashes(root, manifest):
    for line in (HERE / manifest).read_text().splitlines():
        sha, name = line.split()
        if hashlib.sha256((root / name).read_bytes()).hexdigest() != sha:
            raise ValueError(f"File digest does not match: {root / name}")


def check(path, p):
    label = path.name
    m = json.loads((path / "metrics.json").read_text())
    assert m["input"] == label + ".emcraft"
    source = path / m["input"]
    assert json.loads(source.read_text()) == p
    assert hashlib.sha256(source.read_bytes()).hexdigest() == m["sha256"]
    assert (
        hashlib.sha256((path / "model.xml").read_bytes()).hexdigest() == m["xml_sha256"]
    )
    assert m["topology"]["edge_mismatches"] == 0 and m["topology"]["feed_nodes"] == 5
    assert m["topology"]["z_edges"] == len(p["shorts_mm"]) * 5 * 5 * 8
    assert m["openEMS"] == "0.37.0" and m["CSXCAD"] == "0.8.0"
    assert m["target_mhz"] == p["target_mhz"] and m["z0_ohm"] == p["z0_ohm"]
    assert not m["hit_step_limit"] and m["steps"] < m["step_limit"] == 45000
    trace = read(path / "trace.csv")
    width = read(path / "width.csv")
    sweep = read(path / "sweep.csv")
    assert len(trace) == len(width) and len(sweep) == p["points"]
    dt = trace[1][0] - trace[0][0]
    di = trace[1][2] - trace[0][2]
    for j, ((t, _, current_time, _), (tu, *_)) in enumerate(zip(trace, width)):
        close(t / dt, j)
        assert t == tu and abs((current_time - t) / m["dt_s"] - 0.5) < 1e-6
    voltage = [abs(row[1]) for row in trace]
    tail = 20 * math.log10(max(voltage[-max(1, len(trace) // 10) :]) / max(voltage))
    close(tail, m["voltage_tail_db"])
    assert tail < -40
    du, dg, dd = [], [], []
    z = p["z0_ohm"]
    for j, (mhz, db, r, x, re, im) in enumerate(sweep):
        close(
            mhz,
            p["start_mhz"] + j * (p["stop_mhz"] - p["start_mhz"]) / (p["points"] - 1),
        )
        s = -1j * math.tau * 1e6 * mhz
        u = dt * sum(v * cmath.exp(s * t) for t, v, _, _ in trace)
        i = di * sum(a * cmath.exp(s * t) for _, _, t, a in trace)
        avg = (
            2 * u
            + dt
            * sum((a + 2 * (b + c) + d) * cmath.exp(s * t) for t, a, b, c, d in width)
        ) / 8
        gamma = (u - z * i) / (u + z * i)
        weighted = (avg - z * i) / (avg + z * i)
        close(abs(gamma - complex(re, im)), 0)
        close(abs(u / i - complex(r, x)), 0)
        close(20 * math.log10(abs(gamma)), db)
        du.append(abs(avg / u - 1))
        dg.append(abs(weighted - gamma))
        delta = 20 * math.log10(abs(weighted / gamma))
        dd.append(abs(delta))
        if mhz == p["target_mhz"]:
            close(db, m["s11_db"])
            close(r, m["r_ohm"])
            close(x, m["x_ohm"])
            close(1 - abs(gamma) ** 2, m["accepted_w"])
            close(delta, m["width_average_vs_center"]["target_s11_delta_db"])
    fmin, minimum, *_ = min(sweep, key=lambda q: q[1])
    close(fmin, m["min_mhz"])
    close(minimum, m["min_db"])
    for v, key in [
        (du, "max_voltage_relative_delta"),
        (dg, "max_abs_delta_gamma"),
        (dd, "max_s11_delta_db"),
    ]:
        close(max(v), m["width_average_vs_center"][key])
    close(m["forward_w"], 1)
    close(sum(m["flux_faces_w"]), m["radiated_w"])
    close(m["radiation_efficiency"], m["radiated_w"] / m["accepted_w"])
    close(m["total_efficiency"], m["radiated_w"] / m["forward_w"])
    assert 0 < m["total_efficiency"] <= m["radiation_efficiency"] <= 1
    pattern = read(path / "pattern.csv")
    assert len(pattern) == 37 * 72
    peak = max(v[3] for v in pattern)
    close(peak, m["directivity_dbi"])
    close(max(v[4] for v in pattern), m["gain_dbi"])
    close(max(v[5] for v in pattern), m["realized_gain_dbi"])
    sphere = 0
    for j, (theta, phi, q, d, g, rg) in enumerate(pattern):
        assert theta == 5 * (j // 72) and phi == 5 * (j % 72)
        close(q, 10 ** ((d - peak) / 10))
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
        f"{label} {len(sweep)} frequencies, {len(pattern)} directions, "
        f"voltage tail {tail:.2f} dB, max |ΔΓ| across port {max(dg):.5g}"
    )


if __name__ == "__main__":
    directory = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else HERE
    hashes(ROOT, "inputs.sha256")
    hashes(directory, "models.sha256")
    models = projects()
    for label in ("pifa", "slot", "strip", "meander"):
        check(directory / label, models[label])
