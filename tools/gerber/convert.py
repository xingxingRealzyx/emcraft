"""Convert ordered positive RS-274X copper files and a drill program to EMCraft mm polygons."""

import argparse
import itertools
import json
import math
import re
import sys
import warnings
from pathlib import Path
from zipfile import ZipFile

import shapely as sh
from gerbonara import GerberFile
from gerbonara import graphic_primitives as gp
from gerbonara.apertures import CircleAperture
from gerbonara.graphic_objects import Arc, Line
from gerbonara.utils import MM, UnknownStatementWarning
from shapely import LineString, Point, Polygon
from shapely.affinity import rotate, translate


def round_buffer(shape, r, error):
    if r <= 0:
        raise ValueError("Non-positive circular aperture")
    step = math.acos(1 - min(error / r, 0.2))
    return shape.buffer(r, quad_segs=max(4, math.ceil(math.pi / (4 * step))))


def expose(p, err):
    if isinstance(p, gp.Circle):
        return round_buffer(Point(p.x, p.y), p.r, err)
    if isinstance(p, gp.Line):
        return round_buffer(LineString([(p.x1, p.y1), (p.x2, p.y2)]), p.width / 2, err)
    if isinstance(p, gp.Arc):
        pts = list(
            gp.approximate_arc(
                p.cx, p.cy, p.x1, p.y1, p.x2, p.y2, p.clockwise, max_error=err
            )
        )
        pts[-1] = (p.x2, p.y2)
        return round_buffer(LineString(pts), p.width / 2, err)
    if isinstance(p, gp.Rectangle) and p.rotation:
        shape = sh.box(p.x - p.w / 2, p.y - p.h / 2, p.x + p.w / 2, p.y + p.h / 2)
        return rotate(shape, p.rotation, origin=(p.x, p.y), use_radians=True)
    if isinstance(p, (gp.ArcPoly, gp.Rectangle)):
        outline = p.to_arc_poly().approximate_arcs(max_error=err).outline
        return sh.make_valid(Polygon(outline))
    raise ValueError(f"Unsupported primitive {type(p).__name__}")


def legacy_modal(text):
    """Some pre-2014 writers omit the D01 command across interpolation changes."""
    state = None
    for line in text.splitlines():
        s = line.strip()
        if m := re.search(r"D0?([123])\*$", s):
            state = m[1]
        elif re.fullmatch(r"(?:G54)?D\d+\*", s):
            state = None
        elif re.fullmatch(r"(?:G0?[123])?[XY][XYIJ0-9.+-]+\*", s):
            if state != "1":
                raise ValueError(f"Ambiguous legacy operation {s!r}")
            line = s[:-1] + "D01*"
        yield line


def paint(draws):
    """Composite consecutive dark/clear runs without changing the exposure order."""
    image = Polygon()
    for dark, group in itertools.groupby(draws, key=lambda entry: entry[0]):
        drawn = sh.union_all([shape for _, shape in group], grid_size=1e-6)
        image = image.union(drawn) if dark else image.difference(drawn)
    return image


def shapes(objects, error):
    for obj in objects:
        # An equivalent circular width is not an accurate noncircular sweep.
        if isinstance(obj, (Line, Arc)) and (
            not isinstance(obj.aperture, CircleAperture) or obj.aperture.hole_dia
        ):
            raise ValueError("Only solid circular stroke apertures are supported")
        primitives = list(obj.to_primitives(unit=MM))
        dark = obj.polarity_dark
        if all(p.polarity_dark == dark for p in primitives):
            for p in primitives:
                yield dark, expose(p, error)
        else:
            # A void in a flashed aperture must leave earlier copper untouched.
            yield (
                dark,
                paint((p.polarity_dark == dark, expose(p, error)) for p in primitives),
            )


def artwork(text, tolerance, legacy=False):
    if legacy:
        text = "\n".join(legacy_modal(text))
    if re.search(r"%\s*IPNEG", text):
        raise ValueError("Negative image polarity requires an explicit image boundary")
    # A viewer may ignore an unsupported statement. A solver must not silently lose copper.
    with warnings.catch_warnings():
        for kind in (SyntaxWarning, ResourceWarning, UnknownStatementWarning):
            warnings.simplefilter("error", kind)
        try:
            g = GerberFile.from_string(text)
        except Warning as exc:
            raise ValueError(f"Incomplete or ambiguous Gerber file: {exc}") from exc
    return paint(shapes(g.objects, tolerance / 4))


def drill_points(text, spec):
    """Absolute Excellon XY drill files. Reject routing, canned cycles and repeat syntax."""
    if spec["unit"] not in ("inch", "mm") or spec["suppressed"] not in (
        "leading",
        "trailing",
    ):
        raise ValueError("Specify drill units and zero suppression")
    scale = {"inch": 25.4, "mm": 1.0}[spec["unit"]]
    before, after = spec["format"]
    if any(type(n) is not int or n < 0 for n in (before, after)) or not before + after:
        raise ValueError("Expected [integer digits, fractional digits] in drill format")

    def value(digits):
        if not re.fullmatch(r"[+-]?(?:\d+\.?\d*|\.\d+)", digits):
            raise ValueError(f"Malformed drill coordinate {digits!r}")
        if "." in digits:
            return float(digits) * scale
        sign = -1 if digits.startswith("-") else 1
        digits = digits.lstrip("+-")
        if len(digits) > before + after:
            raise ValueError("Excellon coordinate exceeds declared format")
        if spec["suppressed"] == "trailing":
            digits = digits.ljust(before + after, "0")
        return sign * int(digits) * scale / 10**after

    ox, oy = spec["origin_mm"]
    tools = spec["tools"]
    x = y = tool = None
    for line in text.splitlines():
        s = line.strip().split(";")[0].strip()
        if s in ("", "%", "M48", "M95", "G05", "G90"):
            continue
        if s == "M30":
            return
        if m := re.fullmatch(r"(METRIC|INCH|M71|M72)(?:,(LZ|TZ))?(?:,(0+)\.(0+))?", s):
            if (m[1] in ("METRIC", "M71")) != (spec["unit"] == "mm"):
                raise ValueError("Conflicting drill units")
            # In Excellon, LZ means leading zeros are *present*.
            if m[2] and (m[2] == "LZ") != (spec["suppressed"] == "trailing"):
                raise ValueError("Conflicting drill zero suppression")
            if m[3] and (len(m[3]), len(m[4])) != (before, after):
                raise ValueError("Conflicting drill format")
            continue
        if m := re.fullmatch(r"T(\d+)(?:C([0-9.]+))?", s):
            t = str(int(m[1]))
            if t == "0":
                tool = None
                continue
            if t not in tools:
                raise ValueError(f"No definition for drill T{t}")
            tool = tools[t]
            if type(tool["plated"]) is not bool or not positive(tool["diameter_mm"]):
                raise ValueError(f"Invalid diameter or plating for drill T{t}")
            if m[2] and abs(float(m[2]) * scale - tool["diameter_mm"]) > 1e-5:
                raise ValueError(
                    "Excellon tool diameter conflicts with stack description"
                )
            continue
        if m := re.fullmatch(r"(?:X([-+.0-9]+))?(?:Y([-+.0-9]+))?", s):
            if m[1]:
                x = value(m[1]) - ox
            if m[2]:
                y = value(m[2]) - oy
            if x is None or y is None or tool is None:
                raise ValueError("Unspecified drill origin or tool")
            yield (round(x, 6), round(y, 6), tool["diameter_mm"], tool["plated"])
            continue
        raise ValueError(f"Unsupported drill instruction {s!r}")


def regions(copper, tolerance):
    fixed = sh.set_precision(copper, 0.00001)
    fixed = fixed.simplify(tolerance / 2, preserve_topology=True)
    fixed = sh.normalize(sh.set_precision(fixed, 0.00001))

    def xy(ring):
        return [[round(x, 5), round(y, 5)] for x, y in list(ring.coords)[:-1]]

    for p in sh.get_parts(fixed):
        if p.is_empty:
            continue
        if isinstance(p, sh.MultiPolygon):
            yield from regions(p, 0)
            continue
        if not isinstance(p, Polygon):
            continue
        yield {"outer": xy(p.exterior), "holes": [xy(r) for r in p.interiors]}


def positive(value):
    return type(value) in (float, int) and math.isfinite(value) and value > 0


def collect(read, spec):
    layers = spec["layers"]
    extent = spec["size_mm"]
    error = spec["tolerance_mm"]
    ox, oy = spec["origin_mm"]
    if len(extent) != 2 or not all(map(positive, extent)) or not positive(error):
        raise ValueError("Board dimensions and tolerance must be positive")
    if not (math.isfinite(ox) and math.isfinite(oy)):
        raise ValueError("Gerber origin must be finite")
    if type(spec.get("legacy_modal", False)) is not bool:
        raise ValueError("legacy_modal must be a boolean")
    names = [layer["name"] for layer in layers]
    if (
        not names
        or any(not name.strip() for name in names)
        or len(set(names)) != len(names)
    ):
        raise ValueError("Supply uniquely named layers")
    depths = [layer["depth_mm"] for layer in layers]
    if depths[0] != 0 or not all(
        positive(b - a) for a, b in itertools.pairwise(depths)
    ):
        raise ValueError("Depths must increase from zero at the top surface")
    holes = []
    for drill in spec.get("drills", []):
        holes.extend(drill_points(read(drill["file"]), drill))
    board = sh.box(0, 0, *extent)
    if any(not board.covers(Point(x, y)) for x, y, _, _ in holes):
        raise ValueError("Drill center outside board, check units and origins")
    for x, y, d, plated in holes:
        if plated and (
            len(layers) < 2 or min(x, y, extent[0] - x, extent[1] - y) < d / 2
        ):
            raise ValueError(
                "A plated through hole requires two outer layers and a full bore inside the board"
            )
    if len({(x, y) for x, y, _, _ in holes}) != len(holes):
        raise ValueError("Duplicate through drill center")
    mask = sh.union_all(
        [round_buffer(Point(x, y), d / 2, error / 4) for x, y, d, _ in holes]
    )
    result = []
    for layer in layers:
        data = read(layer["file"])
        image = artwork(data, error, spec.get("legacy_modal", False))
        sheet = translate(image, -ox, -oy).intersection(board)
        parts = list(regions(sheet.difference(mask), error))
        result.append(
            {"name": layer["name"], "depth_mm": layer["depth_mm"], "polygons": parts}
        )
    start = layers[0]["depth_mm"]
    end = layers[-1]["depth_mm"]
    return {
        "layers": result,
        "vias_mm": [[x, y, d, start, end] for x, y, d, b in holes if b],
    }


def project_from_template(template, spec, geometry):
    """Replace all conductors, preserving the compatible PCB model's simulation setup."""
    if (
        not isinstance(template, dict)
        or template.get("format") != "emcraft/1"
        or template.get("model") != "pcb_fdtd"
    ):
        raise ValueError("Expected an emcraft/1 pcb_fdtd project template")
    required = {
        "name",
        "substrate",
        "port_mm",
        "mesh",
        "z0_ohm",
        "start_mhz",
        "stop_mhz",
        "points",
        "target_mhz",
    }
    if missing := required - template.keys():
        raise ValueError(f"Missing PCB template fields: {', '.join(sorted(missing))}")
    conductors = dict(top_mm=[], bottom_mm=[], shorts_mm=[], **geometry)
    setup = required | {"model", "format", "environment", "port_width_mm"}
    if extra := template.keys() - setup - conductors.keys():
        raise ValueError(f"Unknown PCB template fields: {', '.join(sorted(extra))}")
    substrate = template["substrate"]
    if (
        not isinstance(substrate, dict)
        or not {"er", "loss_tangent"} <= substrate.keys()
    ):
        raise ValueError("PCB template must provide a substrate material")
    depths = [layer["depth_mm"] for layer in geometry["layers"]]
    for key, expected in zip(
        ("width_mm", "height_mm", "thickness_mm"),
        (*spec["size_mm"], depths[-1]),
        strict=True,
    ):
        if not positive(substrate.get(key)) or substrate[key] != expected:
            raise ValueError(f"Template {key} must match the manifest ({expected} mm)")
    reference = substrate.get("reference_depth_mm")
    if not positive(reference) or reference not in depths[1:]:
        raise ValueError(
            "Template reference_depth_mm must match a copper layer below the top"
        )
    return template | conductors


def convert(args):
    spec = json.loads(args.manifest.read_text(encoding="utf-8"))
    inputs = [args.manifest, args.source]
    if args.project:
        inputs.append(args.project)
    if args.source.is_dir():
        inputs.extend(
            args.source / item["file"]
            for item in (*spec["layers"], *spec.get("drills", []))
        )
    # samefile also catches symlink and hardlink aliases of an input.
    if args.output.exists() and any(args.output.samefile(path) for path in inputs):
        raise ValueError("Refusing to overwrite an input file")
    if args.source.is_dir():
        data = collect(
            lambda name: (args.source / name).read_text(encoding="latin-1"), spec
        )
    else:
        with ZipFile(args.source) as archive:
            data = collect(lambda name: archive.read(name).decode("latin-1"), spec)
    if args.project:
        template = json.loads(args.project.read_text(encoding="utf-8"))
        data = project_from_template(template, spec, data)
    for layer in data["layers"]:
        print(
            layer["name"],
            "polygons",
            len(layer["polygons"]),
            "holes",
            sum(len(p["holes"]) for p in layer["polygons"]),
            file=sys.stderr,
        )
    print("plated through holes", len(data["vias_mm"]), file=sys.stderr)
    args.output.write_text(
        json.dumps(
            data,
            separators=(",", ":"),
            allow_nan=False,
            ensure_ascii=args.project is None,
        )
        + "\n",
        encoding="utf-8",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("source", type=Path, help="Gerber directory or ZIP")
    parser.add_argument(
        "output",
        type=Path,
        help="Geometry JSON or, with --project, a complete .emcraft PCB project",
    )
    parser.add_argument(
        "--project",
        type=Path,
        metavar="TEMPLATE",
        help="Reuse a compatible .emcraft PCB project's setup and replace all conductor geometry",
    )
    args = parser.parse_args()
    try:
        convert(args)
    except (OSError, ValueError, KeyError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
