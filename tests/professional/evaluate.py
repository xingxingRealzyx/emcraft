"""Read-only solver post-processing. No curve is exposed to any simulation."""

import argparse
import csv
import gzip
import json
import math
import subprocess
from pathlib import Path

from extension import additional
from projects import HERE, ROOT, configure, projects


def dump(value):
    return (
        json.dumps(
            value, ensure_ascii=False, allow_nan=False, separators=(",", ":")
        ).encode()
        + b"\n"
    )


def rows(path):
    with path.open() as f:
        return [{k: float(v) for k, v in r.items()} for r in csv.DictReader(f)]


def reference(kind, name, samples, radiation=None):
    return {
        "format": "emcraft-reference/1",
        "name": name,
        "kind": kind,
        "plane": "board",
        "conditions_matched": False,
        "same_mode": False,
        "z0_ohm": 50,
        "samples": samples,
        "radiation": radiation,
    }


def references():
    tests = ROOT / "tests"
    nec = rows(tests / "reference/reference_39.csv")
    beam = rows(tests / "reference/angle_39.csv")
    peak = max(v["total_dbi"] for v in beam)
    target = json.loads((ROOT / "examples/dipole.emcraft").read_bytes())["target_mhz"]
    # The lossless assumption is shared, so NEC efficiency is not independent.
    wire = reference(
        "simulation",
        "NEC2 · 39 段 PEC 偶极子",
        [{"mhz": r["frequency_mhz"], "s11_db": r["s11_db_50ohm"]} for r in nec],
        {
            "mhz": target,
            "peak_gain_dbi": next(
                r["broadside_dbi"] for r in nec if r["frequency_mhz"] == target
            ),
            "pattern": {
                "theta_deg": [r["theta_deg"] for r in beam],
                "phi_deg": [0],
                "normalized_power": [
                    10 ** ((r["total_dbi"] - peak) / 10) for r in beam
                ],
            },
        },
    )
    # Both thin PEC wires use the isolated, fundamental half-wave mode.
    wire["same_mode"] = True
    result = {"dipole": wire}
    dirs = {
        "patch": tests / "patch_openems/refined",
    }
    for case in ["pifa", "slot", "strip", "meander"]:
        dirs[case] = HERE / "openems" / case
    for case, d in dirs.items():
        f = json.loads((d / "metrics.json").read_bytes())
        sweep = rows(d / "sweep.csv")
        pat = rows(d / "pattern.csv")
        theta = sorted({v["theta_deg"] for v in pat})
        phi = sorted({v["phi_deg"] for v in pat})
        assert [(v["theta_deg"], v["phi_deg"]) for v in pat] == [
            (t, p) for t in theta for p in phi
        ]
        assert f["z0_ohm"] == 50
        result[case] = reference(
            "simulation",
            f"openEMS {f['openEMS']} · {case}",
            [{k: r[k] for k in ("mhz", "s11_db", "s11_re", "s11_im")} for r in sweep],
            {
                "mhz": f["target_mhz"],
                "peak_gain_dbi": f["gain_dbi"],
                "efficiency_pct": 100 * f["radiation_efficiency"],
                "pattern": {
                    "theta_deg": theta,
                    "phi_deg": phi,
                    "normalized_power": [v["normalized_power"] for v in pat],
                },
            },
        )
    return result


def compare(tool, data, ref=None):
    command = [tool, "assess", "-"]
    if ref is not None:
        command.append(ref)
    return json.loads(
        subprocess.run(
            command, input=dump(data), stdout=subprocess.PIPE, check=True
        ).stdout
    )


def report_summary(r):
    low = r["samples"][r["min_s11_index"]]
    f = r.get("fields", {})
    return {
        "grid": r.get("grid", r.get("segments")),
        "steps": r.get("steps"),
        "tail_db": r.get("tail_db"),
        "target_db": r["target"]["s11_db"],
        "minimum_mhz": low["mhz"],
        "minimum_db": low["s11_db"],
        "gain_dbi": f.get("peak_gain_dbi", r["target"].get("directivity_dbi")),
        "efficiency_pct": f.get("efficiency_pct"),
        "balance": f.get("balance"),
        "geometry": r.get("geometry"),
        "conformal": r.get("discretization", {}).get("conformal"),
        "independent_delta": r.get("rf", {}).get("max_independent_s11_delta"),
        "converged": r.get("adaptive", {}).get("converged"),
    }


def validate(r, previous, case, p):
    assert r["version"] == "0.7.0"
    if case == "dipole":
        assert r["project"] == p
        return
    # The CLI emits canonical defaults. Normalize the fixture independently.
    assert r["project"] == p, f"model changed in {case}"
    a = r["adaptive"]
    assert len(a["passes"]) <= p["precision"]["passes"]
    assert a["passes"][-1]["grid"] == r["grid"]
    replay = a["passes"][-1].get("short_window")
    if replay:
        assert replay["power_error_pct"] > 1 and replay["steps"] < r["steps"]
        assert r["steps"] == r["observation"]["limit_steps"]
    if r["geometry"]["pass"] and r["fields"]["balance"]["residual_pct"] > 1:
        assert r["steps"] == r["observation"]["limit_steps"]
    assert r["rf"]["board_samples"] and r["discretization"]["conformal"] is not None
    u, v = a["drive_support_mm"]
    for k, span in enumerate([u, v]):
        assert not any(span[0] < x < span[-1] for x in a["extra_mm"][k])
    if previous is None:
        assert a["extra_mm"] == [[], [], []] and len(a["passes"]) == 1
        return
    old = previous["adaptive"]
    assert a["drive_support_mm"] == old["drive_support_mm"]
    assert a["passes"][:-1] == old["passes"]
    assert r["convergence"]["coarse_samples"] == previous["samples"]
    assert r["convergence"]["coarse_grid"] == previous["grid"]
    for k in range(3):
        assert set(old["extra_mm"][k]) <= set(a["extra_mm"][k])
        assert r["grid"][k] - previous["grid"][k] == a["passes"][-1]["added"][k]
    delta = max(
        math.hypot(x["s11_re"] - y["s11_re"], x["s11_im"] - y["s11_im"])
        for x, y in zip(r["samples"], previous["samples"])
    )
    assert abs(delta - r["convergence"]["max_complex_delta"]) < 1e-10


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tool", type=Path, default=ROOT / "target/release/emcraft")
    parser.add_argument(
        "--from-runs", type=Path, help="read archived pass-*.json from new solver runs"
    )
    parser.add_argument(
        "--out", type=Path, help="write references, compact archives and table"
    )
    parser.add_argument("cases", nargs="*")
    parser.add_argument("--extended", action="store_true")
    args = parser.parse_args()
    refs = references()
    out = args.out or HERE
    refdir = out / "references"
    source = HERE
    if args.extended:
        source = source / "extended"
        out = out / "extended"
    reportdir = out / "reports"
    if args.out:
        refdir.mkdir(parents=True, exist_ok=True)
        reportdir.mkdir(parents=True, exist_ok=True)
    for name, value in refs.items():
        path = refdir / (name + ".json")
        if args.out:
            path.write_bytes(dump(value))
        else:
            assert json.loads(path.read_bytes()) == value
    cases = {key: configure(v) for key, v in projects().items()}
    cases["dipole"] = json.loads((ROOT / "examples/dipole.emcraft").read_bytes())
    if args.extended:
        cases = additional()
    table = {}
    for case in args.cases or cases:
        model = json.loads(
            subprocess.check_output(
                [args.tool, "validate", "-"], input=dump(cases[case])
            )
        )
        if args.from_runs:
            f = args.from_runs / (case + ".json")
            last = json.loads(f.read_bytes())
            n = len(last.get("adaptive", {}).get("passes", [None]))
            raw = (
                [
                    json.loads((args.from_runs / case / f"pass-{i}.json").read_bytes())
                    for i in range(1, n + 1)
                ]
                if case != "dipole"
                else [last]
            )
            assert last == raw[-1]
        else:
            raw = json.loads(
                gzip.decompress((source / "reports" / (case + ".json.gz")).read_bytes())
            )
        results = []
        previous = None
        keys = [case] if case in refs else []
        for r in raw:
            validate(r, previous, case, model)
            previous = r
            internal = compare(args.tool, r)
            if case != "dipole":
                assert r["assessment"] == internal, "internal checks changed"
            comparisons = {
                k: compare(args.tool, r, refdir / (k + ".json")) for k in keys
            }
            if not comparisons:
                comparisons["internal"] = internal
            for k, a in comparisons.items():
                assert a["status"] != "pass" and not a["matched_measurement"]
                print(
                    case,
                    len(results) + 1,
                    k,
                    a["status"],
                    " ".join(
                        "—" if m["value"] is None else "{:.5g}".format(m["value"])
                        for m in a["items"]
                    ),
                )
            results.append(dict(report_summary(r), checks=comparisons))
        table[case] = results
        if args.out:
            for r in raw if args.extended else raw[:-1]:
                r["fields"].pop("planes", None)
            (reportdir / (case + ".json.gz")).write_bytes(
                gzip.compress(dump(raw), mtime=0)
            )
    if args.out:
        (out / "metrics.json").write_text(
            json.dumps(table, ensure_ascii=False, indent=2, allow_nan=False) + "\n"
        )
    else:
        saved = json.loads((source / "metrics.json").read_bytes())
        for k, v in table.items():
            assert v == saved[k], k


if __name__ == "__main__":
    main()
