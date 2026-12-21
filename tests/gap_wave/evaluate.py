"""Fixed two-patch test. Compare magnitudes, phases (complex S) and troughs."""

import argparse
import csv
import hashlib
import json
import math
from pathlib import Path
from statistics import fmean

HERE = Path(__file__).resolve().parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--half", action="store_true")
half = parser.parse_args().half if __name__ == "__main__" else False
if half:
    HERE = HERE / "half"
    source = HERE / "project.emcraft"
else:
    source = HERE.parents[1] / "examples/gap-coupled.emcraft"
project = json.loads(source.read_text())
for layer in project["layers"]:
    for poly in layer["polygons"]:
        poly.setdefault("holes", [])
freq = [
    project["start_mhz"]
    + i * (project["stop_mhz"] - project["start_mhz"]) / (project["points"] - 1)
    for i in range(project["points"])
]


def check(curve):
    if [p["mhz"] for p in curve] != freq:
        raise ValueError("Sample grid mismatch")
    gamma = [complex(p["s11_re"], p["s11_im"]) for p in curve]
    if any(
        not (0 < abs(s) < 1 and abs(20 * math.log10(abs(s)) - p["s11_db"]) < 1e-8)
        for s, p in zip(gamma, curve)
    ):
        raise ValueError("Invalid S11")
    return gamma


def em(version):
    data = json.loads((HERE / ("v0" + str(version) + ".json")).read_text())
    if (
        project != {"port_width_mm": 0, **data["project"]}
        or data["version"] != "0." + str(version) + ".0"
    ):
        raise ValueError("Fixture or solver version changed")
    return data, check(data["samples"])


def direct(n):
    meta = json.loads((HERE / f"ref{n}.json").read_text())
    if (
        meta["sha256"] != hashlib.sha256(source.read_bytes()).hexdigest()
        or meta["divisions"] != n
        or len(meta["slot_mm"]) != n + 1
    ):
        raise ValueError("Direct mesh metadata mismatch")
    with (HERE / f"ref{n}.csv").open() as file:
        return check(
            [{k: float(v) for k, v in row.items()} for row in csv.DictReader(file)]
        )


def db(s):
    return 20 * math.log10(abs(s))


def compare(curve, ref):
    diff = [abs(db(s) - db(r)) for s, r in zip(curve, ref)]
    dip = min(range(len(freq)), key=lambda i: abs(curve[i]))
    return {
        "min_mhz": freq[dip],
        "min_db": db(curve[dip]),
        "mae_db": fmean(diff),
        "rms_db": math.sqrt(fmean(x * x for x in diff)),
        "max_db": max(diff),
        "max_at_mhz": freq[diff.index(max(diff))],
        "complex_mae": fmean(abs(s - r) for s, r in zip(curve, ref)),
    }


def evaluate():
    old, a = em(3)
    new, b = em(4)
    for k in ("grid", "step_ps", "min_cell_mm", "cpml_cells", "steps"):
        if old[k] != new[k]:
            raise ValueError(f"Different {k} in the two sweeps")
    coarse = direct(2)
    fine = direct(4)
    cases = {"v03": a, "v04": b, "ref2": coarse, "ref4": fine}
    if not half:
        initial = json.loads((HERE / "initial.json").read_text())
        if initial["project"] != old["project"] or initial["grid"] != old["grid"]:
            raise ValueError("Initial correction control mismatch")
        cases["initial"] = check(initial["samples"])
    result = {k: compare(v, fine) for k, v in cases.items()}
    result["v04_vs_v03"] = compare(b, a)
    result["time_ok"] = all(r["converged"] and r["tail_db"] < -40 for r in (old, new))
    result["reference_sha256"] = hashlib.sha256(source.read_bytes()).hexdigest()
    summary = json.dumps(result, indent=2, allow_nan=False)
    (HERE / "metrics.json").write_text(summary + "\n")
    with (HERE / "sweep.csv").open("w", newline="") as f:
        csvout = csv.writer(f, lineterminator="\n")
        csvout.writerow(["mhz", *[name + "_db" for name in cases]])
        for i, x in enumerate(freq):
            csvout.writerow([x, *[f"{db(c[i]):.8f}" for c in cases.values()]])
    print(summary)


if __name__ == "__main__":
    evaluate()
