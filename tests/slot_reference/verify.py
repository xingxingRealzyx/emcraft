"""Two zero-thickness coplanar strips. Independent 2-D electrostatic references.

Quantities are per length, divided by the uniform permittivity. Neither the
elliptic integral nor the Laplace boundary solver calls the mesh generator.
The optional CLI check reads local aperture coefficients only.
"""
import argparse
import csv
from functools import lru_cache
from itertools import product
import json
from math import atan, exp, isclose, log, log1p, pi, sqrt
import os
from pathlib import Path
import subprocess

for var in ("OPENBLAS_NUM_THREADS", "VECLIB_MAXIMUM_THREADS", "OMP_NUM_THREADS", "MKL_NUM_THREADS"):
    os.environ[var] = "1"
import numpy as np

HERE = Path(__file__).resolve().parent
PANELS = (64, 128, 256, 512)


def agm(a, b):
    """Arithmetic-geometric mean for positive inputs."""
    while abs(a-b) > 1e-15 * a:
        a, b = (a+b)/2, sqrt(a*b)
    return (a+b)/2


def exact(k):
    """C'/epsilon = K(k') / K(k), k = gap / fixed outer span."""
    return agm(1, sqrt(1-k*k)) / agm(1, k)


@lru_cache(None)
def laplace(k, n):
    """Paired, constant-charge boundary elements in unbounded space.

    Right strip [k,1] is at +1/2, its mirror at -1/2. The mirror charge
    has opposite sign. Integration of the Green kernel is analytic, even
    on the panel containing the observation point.
    """
    # Cluster at both edges and resolve decades close to the gap.
    edges = k * np.exp(log(1/k) * np.sin(np.linspace(0, pi/2, n+1))**2)
    edges[0], edges[-1] = k, 1.
    left, right = edges[:-1], edges[1:]
    x = ((left+right)/2)[:, None]

    def primitive(t):
        return t * (np.log(np.abs(t)) - 1)

    # Integral of ln((x+t)/|x-t|), with 2*pi*V_right = pi.
    matrix = (primitive(x+right) - primitive(x+left)
              + primitive(x-right) - primitive(x-left))
    charge_density = np.linalg.solve(matrix, np.full(n, pi))
    return float(charge_density @ (right-left))


def reference():
    for span in (2, 4, 8, 16, 32, 64):
        for gap in (0.75, 0.5, 0.25, 0.125, 0.0625):
            # Unit pitch. Move the interior edges only, holding outer edges fixed.
            before, after = 1/span, gap/span
            delta = exact(after) - exact(before)
            local = 2/pi * log(1/gap)
            row = dict(span_over_pitch=span, gap_over_pitch=gap, exact_delta=delta,
                       log_delta=local, log_error_pct=100*(local/delta - 1))
            for n in PANELS:
                bem = laplace(after, n) - laplace(before, n)
                row[f"bem_{n}_delta"] = bem
                row[f"bem_{n}_error_pct"] = 100*(bem/delta - 1)
            yield row


def intrinsic_ratio(r):
    """Candidate infinite, uniform lattice width divided by pitch."""
    return exp(-np.euler_gamma - r*atan(r) + 0.5*log1p(r*r))


def fixture(gap, direction, height):
    # Two equal half-layers in vacuum. The separate tiny pads satisfy
    # the PCB port requirement. There is no excitation in the mesh command.
    def strip(lo, hi):
        points = [[lo, 3], [hi, 3], [hi, 13], [lo, 13]]
        return {"outer": points if direction == "x" else [p[::-1] for p in points]}

    pad = [[0.5, 0.5, 1.5, 1.5]]
    return dict(format="emcraft/1", model="pcb_fdtd", name="Coplanar slot",
                substrate=dict(width_mm=16, height_mm=16, thickness_mm=2*height,
                               reference_depth_mm=2*height, er=1, loss_tangent=0),
                top_mm=pad, bottom_mm=pad, shorts_mm=[], port_mm=[1, 1],
                layers=[dict(name="middle", depth_mm=height,
                             polygons=[strip(3, 8-gap/2), strip(8+gap/2, 13)])],
                mesh="standard", z0_ohm=50, start_mhz=5000, stop_mhz=8000,
                target_mhz=6000, points=3)


def mesh_checks(cli):
    cases = product((0.235, 0.3525, 0.470, 0.500), (0.01, 0.04, 0.08, 0.15, 0.20), ("x", "y"))
    for height, gap, direction in cases:
        process = subprocess.run([cli, "mesh", "-"], input=json.dumps(fixture(gap, direction, height)),
                                 capture_output=True, text=True, check=True)
        plan = json.loads(process.stdout)
        slots, info = plan["apertures"], plan["discretization"]
        if not slots or len(slots) != info["slot_edges"] or info["unresolved_gaps"]:
            raise ValueError("Expected a complete list of open slot edges")
        pitch = slots[0]["pitch_mm"]
        r = height / pitch
        effective = pitch * intrinsic_ratio(r)
        model = 2/pi * max(0, log(effective/gap))
        # Signed continuum increment from the intrinsic aperture. Negative
        # values would need a wider numerical gap, so the model adds zero.
        delta = exact(gap/10) - exact(effective/10)
        count = sum(a["capacitance_ratio"] > 1 for a in slots)
        if count != info["compensated_edges"] or count != (len(slots) if gap < effective else 0):
            raise ValueError("Unexpected number of corrected edges")
        for edge in slots:
            start, stop = edge["from_mm"], edge["to_mm"]
            d = 0 if direction == "x" else 1
            if (not isclose(stop[d]-start[d], gap) or stop[1-d] != start[1-d]
                    or not isclose(edge["pitch_mm"], pitch) or edge["depth_mm"] != height):
                raise ValueError("Aperture geometry mismatch")
            added = (edge["capacitance_ratio"]-1) * r
            if (not isclose(edge["intrinsic_width_mm"], effective, rel_tol=1e-10)
                    or not isclose(added, model, rel_tol=1e-10)):
                raise ValueError(f"CLI aperture differs from local formula: {added}, {model}")
        yield dict(direction=direction, gap_mm=gap, pitch_mm=pitch, height_mm=height, r=r,
                   intrinsic_width_mm=slots[0]["intrinsic_width_mm"], slot_edges=len(slots),
                   reopened_gaps=info["reopened_gaps"], compensated_edges=count,
                   capacitance_ratio=slots[0]["capacitance_ratio"], cli_delta=added,
                   exact_delta=delta, residual=added-delta,
                   added_error_pct=100*(added/delta-1) if count else None)


def write(path, rows):
    with path.open("w", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        for row in rows:
            writer.writerow({k: round(v, 9) if isinstance(v, float) else v for k, v in row.items()})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--emcraft", type=Path, help="Optional binary for CPU-only mesh checks")
    parser.add_argument("--dest", type=Path, default=HERE)
    args = parser.parse_args()
    rows = list(reference())
    args.dest.mkdir(exist_ok=True, parents=True)
    write(args.dest / "reference.csv", rows)
    for n in PANELS:
        worst = max(abs(r[f"bem_{n}_error_pct"]) for r in rows)
        print(f"{n:3} panels: max absolute relative error {worst:.6f}%")
    for span in sorted({r["span_over_pitch"] for r in rows}):
        err = [r["log_error_pct"] for r in rows if r["span_over_pitch"] == span]
        print(f"span/pitch {span:2}: logarithmic error {min(err):.6f}% to {max(err):.6f}%")
    if args.emcraft:
        native = list(mesh_checks(args.emcraft))
        write(args.dest / "mesh.csv", native)
        print(f"CLI: {len(native)} fixtures, {sum(r['slot_edges'] for r in native)} edges")
