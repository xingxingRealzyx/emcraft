"""Physical models and refinement budgets only. No reference files are read."""

from pathlib import Path
import json
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def projects():
    def read(n):
        return json.loads((ROOT / "examples" / (n + ".emcraft")).read_bytes())

    # Scaled textbook PCB geometries, intentionally not optimized for matching.
    rect = read("patch")

    def planar(name, top, port, shorts=(), width=0.6):
        return dict(
            rect,
            name=name,
            top_mm=top,
            port_mm=port,
            shorts_mm=list(shorts),
            port_width_mm=width,
            mesh="fine",
        )

    return {
        "patch": dict(rect, mesh="fine"),
        "pifa": planar("平面倒 F · 短接柱", [[3, 4, 13, 12]], [6, 8], [[3.5, 8, 0.6]]),
        "slot": planar(
            "开槽贴片 · U 形",
            [[3, 2, 13, 4], [3, 4, 5, 14], [5, 4, 11, 10], [11, 4, 13, 14]],
            [6, 8],
        ),
        "meander": planar(
            "蛇形微带线 · 开路",
            [
                [2, 2, 3, 12],
                [3, 11, 7, 12],
                [6, 4, 7, 11],
                [7, 4, 11, 5],
                [10, 5, 11, 14],
            ],
            [2.5, 3],
        ),
        "strip": planar("开路微带线 · 直线", [[2, 7, 14, 9]], [3, 8]),
        "laminated": read("laminated-patch"),
    }


def configure(p):
    precision = dict(
        conformal=True, coupled_port=True, passes=3, refine_pct=6, delta_s=0.02
    )
    return dict(p, precision=precision)


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for n, p in projects().items():
        (out / (n + ".emcraft")).write_text(
            json.dumps(configure(p), ensure_ascii=False, separators=(",", ":")) + "\n"
        )
