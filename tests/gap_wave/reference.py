"""Independent direct-grid CPU check of the two-rectangle test fixture."""

import argparse
import json
from hashlib import sha256
from pathlib import Path

import CSXCAD
import numpy as np
import openEMS
from CSXCAD.SmoothMeshLines import SmoothMeshLines
from openEMS.physical_constants import EPS0

HERE = Path(__file__).resolve().parent

args = argparse.ArgumentParser(description=__doc__)
args.add_argument("output", type=Path)
args.add_argument("--div", type=int, choices=(2, 4), required=True)
args.add_argument(
    "--half", action="store_true", help="Use the paired 30 micrometre fixture"
)
opt = args.parse_args()
source = (
    HERE / "half/project.emcraft"
    if opt.half
    else HERE.parents[1] / "examples/gap-coupled.emcraft"
)
out = opt.output.resolve()
out.mkdir(parents=True, exist_ok=False)
p = json.loads(source.read_text())
assert p["port_width_mm"] == 0 and not p.get("environment") and not p["shorts_mm"]
sub = p["substrate"]
w, h, t = (sub[k + "_mm"] for k in ["width", "height", "thickness"])
px, py = p["port_mm"]
assert sub["reference_depth_mm"] == t and p["bottom_mm"] == [[0, 0, w, h]]
copper = []
for poly in p["layers"][0]["polygons"]:
    assert not poly.get("holes")
    a, b, c, d = poly["outer"]
    assert a[1] == b[1] and b[0] == c[0] and c[1] == d[1] and d[0] == a[0]
    copper.append([*a, *c])
left, right = copper
g0, g1 = left[2], right[0]
gap = g1 - g0
dz = gap / opt.div
f0 = (p["start_mhz"] + p["stop_mhz"]) * 0.5e6
fd = openEMS.openEMS(NrTS=300000 if opt.half else 150000, EndCriteria=1e-6)
fd.SetGaussExcite(f0, 0.75e6 * (p["stop_mhz"] - p["start_mhz"]))
fd.SetBoundaryCond(["PML_8"] * 6)
csx = CSXCAD.ContinuousStructure()
fd.SetCSX(csx)
mesh = csx.GetGrid()
mesh.SetDeltaUnit(1e-3)


def axis(dim, points):
    dense = SmoothMeshLines(np.unique(np.round(points, 10)), 0.15, ratio=1.3)
    free = SmoothMeshLines(np.r_[dense[0] - 10, dense, dense[-1] + 10], 0.75, ratio=1.3)
    bounds = np.arange(1, 10)
    lines = np.r_[
        free[0] - bounds[::-1] * (free[1] - free[0]),
        free,
        free[-1] + bounds * (free[-1] - free[-2]),
    ]
    mesh.AddLine(dim, lines)
    return lines


X = axis(
    0,
    np.r_[
        0,
        left[0],
        px,
        np.linspace(g0 - 2 * gap, g1 + 2 * gap, 5 * opt.div + 1),
        right[2],
        w,
    ],
)
Y = axis(1, [0, left[1], right[1], py, left[3], right[3], h])
Z = axis(2, np.r_[-t, np.arange(-2 * opt.div, 2 * opt.div + 1) * dz])
inside = X[(X >= g0 - 1e-8) & (X <= g1 + 1e-8)]
assert len(inside) == opt.div + 1 and np.allclose(np.diff(inside), dz)
print("grid", list(map(len, (X, Y, Z))), "resolved gap", inside, flush=True)
board = csx.AddMaterial(
    "dielectric",
    epsilon=sub["er"],
    kappa=2 * np.pi * f0 * EPS0 * sub["er"] * sub["loss_tangent"],
)
board.AddBox([0, 0, -t], [w, h, 0], priority=1)
metal = csx.AddMetal("PEC")
metal.AddBox([0, 0, -t], [w, h, -t], priority=10)
for a, b, c, d in copper:
    metal.AddBox([a, b, 0], [c, d, 0], priority=10)
port = fd.AddLumpedPort(
    1, p["z0_ohm"], [px, py, -t], [px, py, 0], "z", 1.0, priority=20
)
fd.Write2XML(str(out / "model.xml"))
fd.Run(str(out), engine="cpu", numThreads=3, verbose=1)
freq = np.linspace(p["start_mhz"], p["stop_mhz"], p["points"])
port.CalcPort(str(out), freq * 1e6)
s = port.uf_ref / port.uf_inc
assert np.all(np.isfinite(s)) and np.max(abs(s)) < 1
np.savetxt(
    out / "sweep.csv",
    np.c_[freq, 20 * np.log10(abs(s)), s.real, s.imag],
    header="mhz,s11_db,s11_re,s11_im",
    comments="",
    delimiter=",",
)
meta = {
    "engine": "cpu",
    "openEMS": openEMS.__version__,
    "CSXCAD": CSXCAD.__version__,
    "grid": list(map(len, (X, Y, Z))),
    "slot_mm": inside.tolist(),
    "divisions": opt.div,
    "sha256": sha256(source.read_bytes()).hexdigest(),
}
(out / "model.json").write_text(json.dumps(meta, indent=2) + "\n")
