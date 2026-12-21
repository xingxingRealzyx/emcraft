"""Independent CPU reference. Inputs are physical rectangles, never spectra."""

import argparse
import base64
import hashlib
import itertools
import json
import sys
import xml.etree.ElementTree as ET
import zlib
from pathlib import Path

import CSXCAD
import numpy as np
import openEMS
from openEMS.physical_constants import C0, EPS0
from openEMS.ports import UI_data

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.dont_write_bytecode = True
sys.path[:0] = [str(HERE.parent), str(ROOT / "tests/patch_openems")]
from projects import projects
from reference import PML, THREADS, db, farfield, linear, pad, save_csv

NAMES = ("pifa", "slot", "strip", "meander")
PITCH = 0.15  # mm
NZ = 8
LIMIT = 45000


def digest(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def check_inputs():
    for row in (HERE / "inputs.sha256").read_text().splitlines():
        sha, path = row.split()
        if digest(ROOT / path) != sha:
            raise ValueError(f"Reference input changed: {path}")


def geometry(csx, p):
    s = p["substrate"]
    w, h, t = (s[k + "_mm"] for k in ("width", "height", "thickness"))
    x, y = p["port_mm"]
    radius = p["port_width_mm"] / 2
    assert s["reference_depth_mm"] == t and p["bottom_mm"] == [[0, 0, w, h]]
    assert np.isclose(radius, 2 * PITCH)
    metal = csx.AddMetal("PEC")
    metal.AddBox([0, 0, -t], [w, h, -t], priority=10)
    feed = np.linspace(x - radius, x + radius, 5)
    px, py = {0, w, *feed}, {0, h, y}
    for a, b, c, d in p["top_mm"]:
        metal.AddBox([a, b, 0], [c, d, 0], priority=10)
        px.update((a, c))
        py.update((b, d))
    for a, b, size in p["shorts_mm"]:
        # shorts_mm denotes a solid square post, not a plated circular via.
        r = size / 2
        metal.AddBox([a - r, b - r, -t], [a + r, b + r, 0], priority=20)
        px.update((a - r, a + r))
        py.update((b - r, b + r))
    for j, u in enumerate(feed):
        if j != 2:
            probe = csx.AddProbe(f"ut_{j}", p_type=0, weight=-1)
            probe.AddBox([u, y, -t], [u, y, 0])
    # Allow roundoff at exact multiples of pitch. Anchoring both edges
    # and the center ensures a symmetric four-interval port on every grid.
    axes = [linear(sorted(points), PITCH + 1e-12) for points in (px, py)]
    np.testing.assert_allclose(
        axes[0][(axes[0] >= feed[0]) & (axes[0] <= feed[-1])], feed
    )
    return [*axes, np.linspace(-t, 0, NZ + 1)]


def unpack(vtp, tag, dtype):
    """Read openEMS's binary vtkZLibDataCompressor output without VTK."""
    raw = vtp.find(f".//DataArray[@Name='{tag}']").text.strip()
    blocks = int.from_bytes(base64.b64decode(raw[:8])[:4], "little")
    size = 4 * ((4 * (3 + blocks) + 2) // 3)
    header = np.frombuffer(base64.b64decode(raw[:size]), "<u4")
    payload = base64.b64decode(raw[size:])
    offsets = np.r_[0, np.cumsum(header[3:], dtype=int)]
    assert len(payload) == offsets[-1]
    decoded = b"".join(
        zlib.decompress(payload[i:j]) for i, j in itertools.pairwise(offsets)
    )
    return np.frombuffer(decoded, dtype)


def audit(out, p, lines):
    """Compare every openEMS PEC edge to the 3-D union of drawing boxes."""
    vtp = ET.parse(out / "PEC_dump.vtp")
    nodes = unpack(vtp, "Points", "<f4").reshape(-1, 3).astype(float) * 1000
    edges = unpack(vtp, "connectivity", "<i8").reshape(-1, 2)
    indices = np.column_stack(
        [np.searchsorted((v[1:] + v[:-1]) / 2, q) for v, q in zip(lines, nodes.T)]
    )
    for d, a in enumerate(lines):
        np.testing.assert_allclose(a[indices[:, d]], nodes[:, d], atol=3e-6, rtol=0)
    i, j = indices[edges[:, 0]], indices[edges[:, 1]]
    delta = abs(i - j)
    assert np.all(delta.sum(axis=1) == 1)
    lower = np.minimum(i, j)
    shape = tuple(map(len, lines))
    actual = np.ravel_multi_index(lower.T, shape) * 3 + delta.argmax(axis=1)
    assert np.unique(actual).size == len(edges)
    thickness = p["substrate"]["thickness_mm"]
    boxes = [
        (a, b, z, c, d, z)
        for z, key in ((0, "top_mm"), (-thickness, "bottom_mm"))
        for a, b, c, d in p[key]
    ]
    boxes += [
        (x - w / 2, y - w / 2, -thickness, x + w / 2, y + w / 2, 0)
        for x, y, w in p["shorts_mm"]
    ]
    expected = []
    for box in boxes:
        for axis in range(3):
            spans = []
            for k, coords in enumerate(lines):
                if k == axis:
                    coords = (coords[1:] + coords[:-1]) / 2
                spans.append(
                    np.flatnonzero(
                        (coords >= box[k] - 1e-6) & (coords <= box[k + 3] + 1e-6)
                    )
                )
            idx = np.ravel_multi_index(np.ix_(*spans), shape)
            expected.append(3 * idx.ravel() + axis)
    np.testing.assert_array_equal(np.unique(np.concatenate(expected)), np.sort(actual))
    return {
        "pec_edges": len(edges),
        "z_edges": int(delta[:, 2].sum()),
        "edge_mismatches": 0,
        "feed_nodes": 5,
    }


def width_check(out, f, port, n):
    aux = UI_data(["ut_0", "ut_1", "ut_3", "ut_4"], str(out), f * 1e6)
    for clock in aux.ui_time:
        np.testing.assert_array_equal(clock, port.u_time)
    save_csv(
        out / "width.csv",
        "voltage_time_s,left_v,inner_left_v,inner_right_v,right_v",
        port.u_time,
        *aux.ui_val,
    )
    a, b, c, d = aux.ui_f_val
    avg = (a + d + 2 * (b + c + port.uf_tot)) / 8
    zi = port.Z_ref * port.if_tot
    delta = (avg - zi) / (avg + zi) - port.uf_ref / port.uf_inc
    change = 20 * np.log10(abs((avg - zi) / (avg + zi) * port.uf_inc / port.uf_ref))
    return {
        "max_voltage_relative_delta": float(max(abs(avg / port.uf_tot - 1))),
        "max_abs_delta_gamma": float(max(abs(delta))),
        "max_s11_delta_db": float(max(abs(change))),
        "target_s11_delta_db": float(change[n]),
    }


def solve(name, out, mode):
    check_inputs()
    assert openEMS.__version__ == "0.37.0" and CSXCAD.__version__ == "0.8.0"
    if mode != "post":
        out.mkdir(parents=True, exist_ok=False)
    p = projects()[name]
    source = out / (name + ".emcraft")
    text = json.dumps(p, ensure_ascii=False, separators=(",", ":")) + "\n"
    if mode != "post":
        source.write_text(text)
    assert source.read_text() == text
    s = p["substrate"]
    t = s["thickness_mm"]
    x, y = p["port_mm"]
    z0 = p["z0_ohm"]
    r = p["port_width_mm"] / 2
    f = np.linspace(p["start_mhz"], p["stop_mhz"], p["points"])
    f0, fc = (f[0] + f[-1]) * 0.5e6, (f[-1] - f[0]) * 0.9e6
    target = p["target_mhz"]
    n = list(f).index(target)
    fd = openEMS.openEMS(NrTS=LIMIT, EndCriteria=1e-5, OverSampling=8)
    fd.SetGaussExcite(f0, fc)
    fd.SetBoundaryCond([f"PML_{PML}"] * 6)
    csx = CSXCAD.ContinuousStructure()
    fd.SetCSX(csx)
    mesh = csx.GetGrid()
    mesh.SetDeltaUnit(1e-3)
    board = csx.AddMaterial(
        "board",
        epsilon=s["er"],
        kappa=2 * np.pi * f0 * EPS0 * s["er"] * s["loss_tangent"],
    )
    board.AddBox([0, 0, -t], [s["width_mm"], s["height_mm"], 0], priority=1)
    wave = C0 / (f[-1] * 1e3)
    lines = [pad(a, wave) for a in geometry(csx, p)]
    for i, axis in enumerate(lines):
        mesh.AddLine(i, axis)
    lo, hi = [a[PML + 2] for a in lines], [a[-PML - 3] for a in lines]
    port = fd.AddLumpedPort(
        1, z0, [x - r, y, -t], [x + r, y, 0], "z", 1.0, priority=5000
    )
    fd.CreateNF2FFBox(start=lo, stop=hi, frequency=[target * 1e6], over_sampling=4)
    if mode != "post":
        fd.Write2XML(str(out / "model.xml"))
    xml_sha = digest(out / "model.xml")
    grid = list(map(len, lines))
    print(name, grid, xml_sha, flush=True)
    if mode == "xml":
        return
    if (
        f"{xml_sha}  {name}/model.xml"
        not in (HERE / "models.sha256").read_text().splitlines()
    ):
        raise ValueError("Input model changed")
    if mode != "post":
        status = fd.Run(
            str(out),
            setup_only=mode == "setup",
            engine="cpu",
            numThreads=THREADS,
            verbose=1,
            debug_PEC=True,
            dump_statistics=True,
            showProbeDiscretization=True,
        )
        if status:
            raise RuntimeError(f"openEMS failed {status}")
    topology = audit(out, p, lines)
    print(topology, flush=True)
    if mode == "setup":
        return
    port.CalcPort(str(out), f * 1e6)
    gamma = port.uf_ref / port.uf_inc
    z = port.uf_tot / port.if_tot
    np.testing.assert_allclose(gamma, (z - z0) / (z + z0), atol=1e-8)
    refl = db(abs(gamma) ** 2)
    save_csv(
        out / "sweep.csv",
        "mhz,s11_db,r_ohm,x_ohm,s11_re,s11_im",
        f,
        refl,
        z.real,
        z.imag,
        gamma.real,
        gamma.imag,
    )
    save_csv(
        out / "trace.csv",
        "voltage_time_s,voltage_v,current_time_s,current_a",
        port.u_time,
        port.ut_tot,
        port.i_time,
        port.it_tot,
    )
    pin, accepted = port.P_inc[n], port.P_acc[n]
    np.testing.assert_allclose(accepted / pin, 1 - abs(gamma[n]) ** 2)
    center = np.array([s["width_mm"], s["height_mm"], -t]) * 0.5e-3
    ff = farfield(out, target * 1e6, pin, accepted, center)
    stats = np.loadtxt(out / "openEMS_stats.txt", comments="%", usecols=0)
    assert int(stats[0]) == np.prod(grid)
    tail = max(1, len(port.ut_tot) // 10)
    tail_db = 20 * np.log10(max(abs(port.ut_tot[-tail:])) / max(abs(port.ut_tot)))
    meta = dict(
        input=source.name,
        sha256=digest(source),
        xml_sha256=xml_sha,
        voltage_tail_db=tail_db,
        openEMS=openEMS.__version__,
        CSXCAD=CSXCAD.__version__,
        cpu_threads=THREADS,
        grid=grid,
        min_step_mm=[min(np.diff(a)) for a in lines],
        nf2ff_start_mm=lo,
        nf2ff_stop_mm=hi,
        target_mhz=target,
        s11_db=refl[n],
        min_mhz=f[refl.argmin()],
        min_db=refl.min(),
        z0_ohm=z0,
        r_ohm=z[n].real,
        x_ohm=z[n].imag,
        steps=int(stats[2]),
        dt_s=stats[1],
        step_limit=LIMIT,
        hit_step_limit=bool(stats[2] >= LIMIT),
        topology=topology,
        width_average_vs_center=width_check(out, f, port, n),
        **ff,
    )
    result = json.dumps(meta, indent=2, allow_nan=False)
    (out / "metrics.json").write_text(result + "\n")
    print(result)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("example", choices=NAMES)
    parser.add_argument("out", type=Path)
    parser.add_argument(
        "--mode", choices=("xml", "setup", "solve", "post"), default="solve"
    )
    args = parser.parse_args()
    solve(args.example, args.out.resolve(), args.mode)
