"""Compare two saved Metal runs. Never use a reference to drive meshing."""
import argparse
import json
from pathlib import Path
import subprocess


COUNTERS = ("missing", "disconnected", "shared_nodes", "unresolved_gaps", "subcell_vias")


def read(path):
    return json.loads(path.read_bytes())


def risks(report):
    return [
        report["discretization" if k == "subcell_vias" else "geometry"][k]
        for k in COUNTERS
    ]


def check(root, name, solver):
    final = read(root / (name + ".json"))
    steps = []
    prior = None
    for row in final["adaptive"]["passes"]:
        archive = root / name / f"pass-{row['pass']}.json"
        report = read(archive)
        replay = json.loads(subprocess.check_output([solver, "replay-mesh", archive]))
        assert report["grid"] == replay["grid"] == row["grid"]
        assert risks(report) == risks(replay)
        assert report["geometry"]["pass"] == row["geometry_ok"] == (not any(risks(report)))
        assert report["adaptive"]["drive_support_mm"] == final["adaptive"]["drive_support_mm"]
        if not row["geometry_ok"] or (steps and not steps[-1]["clear"]):
            assert not row["converged"]
        if name.endswith("-current"):
            repair = row.get("geometry_refinement")
            assert bool(repair) == (not row["geometry_ok"])
            if repair:
                assert [repair["before"][k] for k in COUNTERS] == risks(report)
            if prior:
                last = prior["adaptive"]["passes"][-1].get("geometry_refinement")
                if last:
                    assert [last["after"][k] for k in COUNTERS] == risks(report)
                    assert all(last["after"][k] <= last["before"][k] for k in COUNTERS)
                    for d in range(2):
                        diff = set(report["adaptive"]["extra_mm"][d]) - set(prior["adaptive"]["extra_mm"][d])
                        assert sorted(diff) == last["accepted_mm"][d]
                        assert len(diff) <= last["budget"][d]
        prior = report
        steps.append(dict(grid=row["grid"], risk=risks(report), clear=row["geometry_ok"],
                          converged=row["converged"], max_delta_s=row["max_delta_s"],
                          power_error_pct=row["power_error_pct"], tail_db=row["tail_db"]))
    assert prior == final
    return final["project"], final["adaptive"]["drive_support_mm"], steps


def extend(solver, runs, root, replay):
    """Separate five-pass experiment. Preserve every three-pass report."""
    if not replay:
        root.mkdir()
    for name in ("neck", "island"):
        model = read(Path(__file__).with_name(name + ".emcraft"))
        model["precision"]["passes"] = 5
        fixture = root / (name + ".emcraft")
        if not replay:
            with fixture.open("x") as f:
                json.dump(model, f, ensure_ascii=False)
            with (root / (name + ".json")).open("xb") as sink:
                subprocess.run([solver, "adaptive", fixture, root / name],
                               check=True, stdout=sink)
        assert read(fixture) == model
        _, drive, steps = check(root, name, solver)
        assert 3 <= len(steps) <= 5
        assert all(row["clear"] for row in steps[1:])
        for index in range(1, 4):
            archive = f"pass-{index}.json"
            ref = read(runs / (name + "-current") / archive)
            now = read(root / name / archive)
            ref["project"]["precision"]["passes"] = 5
            assert ref["project"] == now["project"]
            assert ref["grid"] == now["grid"]
            assert ref["adaptive"]["extra_mm"] == now["adaptive"]["extra_mm"]
            assert ref["adaptive"]["drive_support_mm"] == drive
            assert ref["samples"] == now["samples"]
        print(json.dumps({name: steps}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("current", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--replay-only", action="store_true", help="audit saved archives on CPU")
    parser.add_argument("--extend-current", type=Path,
                        help="use a separate directory for five-pass follow-up runs")
    args = parser.parse_args()
    if args.extend_current:
        extend(args.current.resolve(), args.out, args.extend_current, args.replay_only)
        return
    if not args.replay_only:
        args.out.mkdir()
    for name in ("neck", "island", "slot"):
        fixture = Path(__file__).with_name(name + ".emcraft")
        results = []
        for version, solver in (("baseline", args.baseline), ("current", args.current)):
            run = name + "-" + version
            if not args.replay_only:
                with (args.out / (run + ".json")).open("xb") as sink:
                    subprocess.run([solver.resolve(), "adaptive", fixture, args.out / run],
                                   check=True, stdout=sink)
            results.append(check(args.out, run, solver.resolve()))
        old, new = results
        assert old[:2] == new[:2]
        assert old[2][0]["grid"] == new[2][0]["grid"]
        assert old[2][0]["risk"] == new[2][0]["risk"]
        assert any(old[2][0]["risk"])
        assert sum(old[2][-1]["risk"]) > sum(new[2][-1]["risk"])
        if name == "slot":
            assert new[2][-1]["risk"] == [0, 0, 0, 1, 0]
            assert not new[2][-1]["clear"]
            stop = read(args.out / "slot-current.json")["adaptive"]["passes"][-1]["geometry_refinement"]
            assert sum(stop["protected_cells"]) > 0 and stop["stopped"]
        else:
            assert not any(new[2][-1]["risk"])
        print(json.dumps({name: dict(baseline=old[2], current=new[2])}))


if __name__ == "__main__":
    main()
