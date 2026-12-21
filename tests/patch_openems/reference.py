"""Independent openEMS runs. No EMCraft solution or measurements are read."""

import argparse
import hashlib
import itertools
import json
import sys
from pathlib import Path

import CSXCAD
import h5py
import numpy as np
import openEMS
from openEMS import _nf2ff
from openEMS.nf2ff import nf2ff_results
from openEMS.physical_constants import C0, EPS0, Z0

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
THREADS = 6
PML = 8
HASH = {
    "patch": "8e30f5c4198591f4596e455476bd9923757b754916d7ca7884b1c942420ebdcf",
}
sys.dont_write_bytecode = True


def linear(points, maximum):
    return np.concatenate(
        [
            [points[0]],
            *[
                np.linspace(a, b, int(np.ceil((b - a) / maximum)) + 1)[1:]
                for a, b in itertools.pairwise(points)
            ],
        ]
    )


def pad(lines, wave):
    """Increase spacing outside the board, then leave a uniform pad for PML."""
    ends = []
    for d in (lines[1] - lines[0], lines[-1] - lines[-2]):
        offset = 0
        extra = []
        while offset < 0.33 * wave or d < wave / 24:
            d = min(d * 1.32, wave / 24)
            offset += d
            extra.append(offset)
        ends.append(np.r_[extra, offset + d * np.arange(1, PML + 3)])
    return np.r_[lines[0] - ends[0][::-1], lines, lines[-1] + ends[1]]


def save_csv(file, columns, *values):
    data = np.column_stack([np.ravel(v) for v in values])
    assert np.isfinite(data).all()
    np.savetxt(file, data, fmt="%.12g", delimiter=",", comments="", header=columns)


def db(power):
    return 10 * np.log10(power)


def integrate_face(e_file, h_file, index):
    """Integrate raw lattice fields in SI units without the NF2FF library."""
    normal = index // 2
    a, b = (normal + 1) % 3, (normal + 2) % 3
    with h5py.File(e_file) as eh, h5py.File(h_file) as hh:
        axes = []
        for key in ("Mesh/x", "Mesh/y", "Mesh/z"):
            axes.append(eh[key][:])
            np.testing.assert_array_equal(axes[-1], hh[key][:])
        E, H = [d["FieldData/FD/f0"][:].astype(np.complex128) for d in (eh, hh)]
    assert E.shape == H.shape == (3, *map(len, axes)) and len(axes[normal]) == 1
    flux = 0.5 * (E[a] * H[b].conj() - E[b] * H[a].conj()).real
    flux = np.moveaxis(flux, (a, b, normal), (0, 1, 2))[:, :, 0]
    outward = 1 if index % 2 else -1
    return float(outward * np.trapezoid(np.trapezoid(flux, axes[b]), axes[a]))


def farfield(out, target, pin, accepted, center):
    # Call the same backend as nf2ff.CalcNF2FF, with an explicit thread count
    # and all six E/H file pairs mandatory. Center in metres, radius 1 m.
    theta, phi = np.arange(0, 181, 5), np.arange(0, 360, 5)
    transform = _nf2ff._nf2ff(
        [target], np.deg2rad(theta), np.deg2rad(phi), center, numThreads=THREADS
    )
    transform.SetRadius(1.0)
    faces = []
    for i in range(6):
        et, ht = (str(out / f"nf2ff_{field}_{i}.h5") for field in ("E", "H"))
        faces.append(integrate_face(et, ht, i) / pin)
        if not transform.AnalyseFile(et, ht):
            raise RuntimeError(f"Invalid NF2FF face {i}")
    output = str(out / "farfield.h5")
    transform.Write2HDF5(output)
    ff = nf2ff_results(output)
    assert np.allclose(ff.theta, np.deg2rad(theta)) and np.allclose(
        ff.phi, np.deg2rad(phi)
    )
    assert np.isclose(ff.freq[0], target) and np.isclose(ff.r[0], 1)
    U = ff.P_rad[0]
    assert U.shape == (len(theta), len(phi)) and np.min(U) > 0
    np.testing.assert_allclose(U, ff.E_norm[0] ** 2 / (2 * Z0), rtol=2e-5, atol=0)
    radiated = float(ff.Prad[0])
    assert radiated > 0 and pin > 0 and accepted > 0
    np.testing.assert_allclose(sum(faces), radiated / pin, rtol=1e-5, atol=0)
    D = 4 * np.pi * U / radiated
    np.testing.assert_allclose(D.max(), ff.Dmax[0], rtol=2e-6)
    omega = (
        2
        * np.pi
        * np.trapezoid(U.mean(axis=1) * np.sin(np.deg2rad(theta)), np.deg2rad(theta))
    )
    gain, realized = 4 * np.pi * U / accepted, 4 * np.pi * U / pin
    t, p = np.meshgrid(theta, phi, indexing="ij")
    save_csv(
        out / "pattern.csv",
        "theta_deg,phi_deg,normalized_power,directivity_dbi,gain_dbi,realized_gain_dbi",
        t,
        p,
        U / U.max(),
        db(D),
        db(gain),
        db(realized),
    )
    peak = np.unravel_index(U.argmax(), U.shape)
    return {
        "directivity_dbi": db(D.max()),
        "gain_dbi": db(gain.max()),
        "realized_gain_dbi": db(realized.max()),
        "radiation_efficiency": radiated / accepted,
        "total_efficiency": radiated / pin,
        "peak_theta_deg": int(t[peak]),
        "peak_phi_deg": int(p[peak]),
        "flux_faces_w": faces,
        "forward_w": 1.0,
        "accepted_w": accepted / pin,
        "radiated_w": radiated / pin,
        "sphere_integral_w": omega / pin,
        "sphere_minus_flux_fraction": omega / radiated - 1,
    }


def simulate(name, out, post, setup, xml, refined):
    if not post:
        out.mkdir(parents=True, exist_ok=False)
    source = ROOT / f"examples/{name}.emcraft"
    sha = hashlib.sha256(source.read_bytes()).hexdigest()
    assert sha == HASH[name]
    p = json.loads(source.read_text())
    s = p["substrate"]
    w, h, t, d = [
        s[k + "_mm"] for k in ("width", "height", "thickness", "reference_depth")
    ]
    x, y = p["port_mm"]
    r = p.get("port_width_mm", 0) / 2
    z0 = p["z0_ohm"]
    f = np.linspace(p["start_mhz"], p["stop_mhz"], p["points"])
    target = p["target_mhz"]
    n = list(f).index(target)
    f0 = (f[0] + f[-1]) * 0.5e6
    fc = (f[-1] - f[0]) * 0.9e6
    wave = C0 / (f[-1] * 1e3)
    limit = 45000
    fd = openEMS.openEMS(NrTS=limit, EndCriteria=1e-5, OverSampling=8)
    fd.SetGaussExcite(f0, fc)
    fd.SetBoundaryCond([f"PML_{PML}"] * 6)
    csx = CSXCAD.ContinuousStructure()
    fd.SetCSX(csx)
    mesh = csx.GetGrid()
    mesh.SetDeltaUnit(1e-3)
    substrate = csx.AddMaterial(
        "board",
        epsilon=s["er"],
        kappa=2 * np.pi * f0 * EPS0 * s["er"] * s["loss_tangent"],
    )
    substrate.AddBox([0, 0, -t], [w, h, 0], priority=1)
    pec = csx.AddMetal("PEC")
    assert not r
    assert s["reference_depth_mm"] == t and p["bottom_mm"] == [[0, 0, w, h]]
    a, b, c, e = p["top_mm"][0]
    size, nz = (0.15, 8) if refined else (0.20, 6)
    axes = [
        linear([0, a, x, c, w], size),
        linear([0, b, y, e, h], size),
        np.linspace(-t, 0, nz + 1),
    ]
    pec.AddBox([a, b, 0], [c, e, 0], priority=10)
    pec.AddBox([0, 0, -t], [w, h, -t], priority=10)
    lines = [pad(a, wave) for a in axes]
    for i, axis in enumerate(lines):
        mesh.AddLine(i, axis)
    nodes = list(map(len, lines))
    lo = [a[PML + 2] for a in lines]
    hi = [a[-PML - 3] for a in lines]
    port = fd.AddLumpedPort(
        1, z0, [x - r, y, -d], [x + r, y, 0], "z", 1.0, priority=5000
    )
    fd.CreateNF2FFBox(start=lo, stop=hi, frequency=[target * 1e6], over_sampling=4)
    print(name, nodes, "min cells (mm)", [min(np.diff(a)) for a in lines], flush=True)
    if not post:
        fd.Write2XML(str(out / "model.xml"))
    xml_sha = hashlib.sha256((out / "model.xml").read_bytes()).hexdigest()
    label = name + ("-refined" if refined else "")
    print("XML SHA-256", xml_sha, flush=True)
    expected = {
        line.split()[1]: line.split()[0]
        for line in (HERE / "models.sha256").read_text().splitlines()
    }
    if expected[f"{label}/model.xml"] != xml_sha:
        raise RuntimeError(
            f"Model changed for {label}, check mesh/inputs and openEMS build"
        )
    if xml:
        return
    if not post:
        status = fd.Run(
            str(out),
            setup_only=setup,
            engine="cpu",
            numThreads=THREADS,
            verbose=1,
            debug_PEC=True,
            dump_statistics=True,
            showProbeDiscretization=True,
        )
        if status:
            raise RuntimeError(f"openEMS failed {status}")
    if setup:
        return
    port.CalcPort(str(out), f * 1e6)
    gamma = port.uf_ref / port.uf_inc
    z = port.uf_tot / port.if_tot
    np.testing.assert_allclose(gamma, (z - z0) / (z + z0), atol=1e-8)
    assert np.max(abs(gamma)) < 1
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
    pin, accepted = port.P_inc[n], port.P_acc[n]
    np.testing.assert_allclose(accepted / pin, 1 - abs(gamma[n]) ** 2)
    ff = farfield(out, target * 1e6, pin, accepted, np.array([w, h, -t]) * 0.5e-3)
    stats = np.loadtxt(out / "openEMS_stats.txt", comments="%", usecols=0)
    save_csv(
        out / "trace.csv",
        "voltage_time_s,voltage_v,current_time_s,current_a",
        port.u_time,
        port.ut_tot,
        port.i_time,
        port.it_tot,
    )
    tail = max(1, len(port.ut_tot) // 10)
    tail_db = 20 * np.log10(max(abs(port.ut_tot[-tail:])) / max(abs(port.ut_tot)))
    if int(stats[0]) != np.prod(nodes):
        raise RuntimeError("Grid differs from the requested run")
    meta = dict(
        input=source.name,
        sha256=sha,
        xml_sha256=xml_sha,
        voltage_tail_db=tail_db,
        openEMS=openEMS.__version__,
        CSXCAD=CSXCAD.__version__,
        cpu_threads=THREADS,
        grid=nodes,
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
        step_limit=limit,
        hit_step_limit=bool(stats[2] >= limit),
        **ff,
    )
    result = json.dumps(meta, indent=2, allow_nan=False)
    (out / "metrics.json").write_text(result + "\n")
    print(result)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("example", choices=HASH)
    parser.add_argument("out", type=Path)
    group = parser.add_mutually_exclusive_group()
    group.add_argument(
        "--post", action="store_true", help="Postprocess existing raw openEMS files"
    )
    group.add_argument(
        "--setup", action="store_true", help="Check geometry without iterating"
    )
    group.add_argument(
        "--xml", action="store_true", help="Write only the openEMS model"
    )
    parser.add_argument(
        "--refined", action="store_true", help="Independent mesh sensitivity check"
    )
    args = parser.parse_args()
    simulate(
        args.example, args.out.resolve(), args.post, args.setup, args.xml, args.refined
    )
