"""Isolate finite-record error on the final slot grid."""

import argparse
import os
import gzip
import json
from pathlib import Path

from evaluate import HERE, compare, dump, report_summary
from projects import ROOT


def analyze(base, full):
    for key in ("grid", "project", "step_ps", "discretization", "geometry"):
        assert full[key] == base[key]
    assert full["replay"]["extra_mm"] == base["adaptive"]["extra_mm"]
    assert full["replay"]["original_steps"] == base["steps"]
    assert full["steps"] == base["observation"]["limit_steps"]
    assert full["steps"] > base["steps"]
    results = {}
    for label, r in [("baseline", base), ("full_window", full)]:
        a = compare(Path(os.getenv("CARGO_TARGET_DIR", ROOT / "target")) / "release/emcraft", r, HERE / "references/slot.json")
        results[label] = {**report_summary(r), "metrics": a["items"]}
    return results


def drive_check():
    experiment = json.loads((HERE / "port-control.json").read_bytes())
    reference = json.loads(
        gzip.decompress((HERE / "reports/patch.json.gz").read_bytes())
    )
    assert len(reference) == 3
    for k, r in enumerate(reference):
        before = experiment["before"][k]
        after = experiment["fixed"][k]
        assert before["grid"] == after["grid"] == r["grid"]
        assert after["samples"] == r["samples"]
        assert after["drive_support_mm"] == r["adaptive"]["drive_support_mm"]
        assert after["extra_mm"] == r["adaptive"]["extra_mm"]
        if k < 2:
            assert before["samples"] == after["samples"]
    for label, seq in experiment.items():
        area = []
        for s in seq:
            u, v = s["drive_support_mm"]
            area.append((u[2] - u[0]) * (v[2] - v[0]) / 4)
        delta = max(
            abs(complex(x["s11_re"] - y["s11_re"], x["s11_im"] - y["s11_im"]))
            for x, y in zip(seq[-2]["samples"], seq[-1]["samples"])
        )
        print("drive", label, area, delta)
        ratio = 0.25 if label == "before" else 1
        assert abs(area[-1] / area[-2] - ratio) < 1e-9


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--verify", action="store_true")
    parser.add_argument("--from-run", type=Path)
    args = parser.parse_args()
    baseline = json.loads(
        gzip.decompress((HERE / "reports/slot-early.json.gz").read_bytes())
    )[-1]
    archive = HERE / "reports/slot-window.json.gz"
    output = HERE / "window.json"
    if args.verify:
        drive_check()
        full = json.loads(gzip.decompress(archive.read_bytes()))
        results = analyze(baseline, full)
        assert results == json.loads(output.read_bytes())
    else:
        full = json.loads(args.from_run.read_bytes())
        full["fields"].pop("planes")
        results = analyze(baseline, full)
        archive.write_bytes(gzip.compress(dump(full), mtime=0))
        output.write_text(json.dumps(results, indent=2, ensure_ascii=False) + "\n")
    for k, v in results.items():
        print(k, v["steps"], v["tail_db"], v["balance"]["residual_pct"])


if __name__ == "__main__":
    main()
