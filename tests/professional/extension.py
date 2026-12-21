"""Prepare an independent budget sensitivity run without changing acceptance limits."""
import json
from pathlib import Path
import sys

from projects import projects, configure


def additional():
    return {
        name: dict(q, precision=dict(q["precision"], passes=6))
        for name, p in projects().items()
        if name in ("patch", "pifa", "slot", "strip", "meander", "laminated")
        for q in [configure(p)]
    }


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(exist_ok=True)
    for name, model in additional().items():
        (out / (name + ".emcraft")).write_text(json.dumps(model, ensure_ascii=False) + "\n")
