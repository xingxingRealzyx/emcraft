"""Small hand-authored boards, independent of any benchmark or downloaded file."""

import json
import math
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from convert import artwork, collect, drill_points, legacy_modal, project_from_template
from shapely import MultiPolygon, Point, Polygon


def rs274x(drawing):
    return "%FSLAX33Y33*%\n%MOMM*%\n" + drawing.strip() + "\nM02*\n"


TOP = rs274x("""
%ADD10C,2*%
%ADD11C,0.6*%
G01*
G36*
X10000Y15000D02*
X20000Y15000D01*
X20000Y21000D01*
X10000Y21000D01*
X10000Y15000D01*
G37*
%LPC*%
D10*
X15000Y18000D03*
%LPD*%
D11*
X15000Y18000D03*
""")

BOTTOM = rs274x("""
%ADD10R,12X6*%
D10*
X15000Y18000D03*
""")

DRILL = """
M48
METRIC,TZ,000.000
T01C0.6
T02C1.0
%
G90
T01
X3000Y2000
Y4000
T02
X9.0Y3.0
M30
"""


def drill_spec():
    return {
        "file": "board.drl",
        "unit": "mm",
        "format": [3, 3],
        "suppressed": "leading",
        "origin_mm": [1, 0],
        "tools": {
            "1": {"diameter_mm": 0.6, "plated": True},
            "2": {"diameter_mm": 1.0, "plated": False},
        },
    }


def board():
    return {
        "origin_mm": [10, 15],
        "size_mm": [10, 6],
        "tolerance_mm": 0.005,
        "layers": [
            {"name": "front", "file": "top.gbr", "depth_mm": 0},
            {"name": "back", "file": "back.gbr", "depth_mm": 1.52},
        ],
        "drills": [drill_spec()],
    }


def read(name):
    return {"top.gbr": TOP, "back.gbr": BOTTOM, "board.drl": DRILL}[name]


def mesh(layer):
    return MultiPolygon([Polygon(p["outer"], p["holes"]) for p in layer["polygons"]])


def template():
    return {
        "format": "emcraft/1",
        "model": "pcb_fdtd",
        "name": "双层板",
        "substrate": {
            "width_mm": 10,
            "height_mm": 6,
            "thickness_mm": 1.52,
            "reference_depth_mm": 1.52,
            "er": 4.25,
            "loss_tangent": 0.015,
        },
        "top_mm": [[0, 0, 10, 6]],
        "bottom_mm": [[0, 0, 10, 6]],
        "shorts_mm": [[3, 3, 0.2]],
        "environment": [
            {
                "kind": "dielectric",
                "name": "盖板",
                "bounds_mm": [1, 2, 0.8, 6, 5, 1.8],
                "er": 2.1,
                "loss_tangent": 0.01,
            }
        ],
        "port_mm": [5, 3],
        "port_width_mm": 0.2,
        "mesh": "standard",
        "z0_ohm": 50,
        "start_mhz": 2000,
        "stop_mhz": 3000,
        "points": 101,
        "target_mhz": 2450,
    }


class CliTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.spec = self.folder / "stack.json"
        self.spec.write_text(json.dumps(board()))
        self.project = self.folder / "template.emcraft"
        self.project.write_text(json.dumps(template()))
        self.archive = self.folder / "board.zip"
        with ZipFile(self.archive, "w") as z:
            for name in ("top.gbr", "back.gbr", "board.drl"):
                (self.folder / name).write_text(read(name))
                z.writestr(name, read(name))

    def cli(self, source, output, *options, check=True):
        converter = Path(__file__).with_name("convert.py")
        return subprocess.run(
            [sys.executable, converter, self.spec, source, output, *options],
            check=check,
            capture_output=True,
            text=True,
        )

    def test_cli_directory_and_zip(self):
        expected = json.dumps(collect(read, board()), separators=(",", ":")) + "\n"
        for source in (self.folder, self.archive):
            output = self.folder / (source.name + ".json")
            self.cli(source, output)
            self.assertEqual(output.read_bytes(), expected.encode())

    def test_project_supplies_setup_and_replaces_all_copper(self):
        output = self.folder / "board.emcraft"
        expected = dict(
            template(), top_mm=[], bottom_mm=[], shorts_mm=[], **collect(read, board())
        )
        self.cli(self.archive, output, "--project", self.project)
        self.assertEqual(json.loads(output.read_text()), expected)
        # A previously imported template must also discard all of its layers and vias.
        old = dict(
            template(),
            top_mm=[],
            bottom_mm=[],
            shorts_mm=[],
            layers=[{"name": "Old", "depth_mm": 0, "polygons": []}],
            vias_mm=[[7, 3, 1, 0, 1.52]],
        )
        self.project.write_text(json.dumps(old))
        self.cli(self.folder, output, "--project", self.project)
        self.assertEqual(json.loads(output.read_text()), expected)
        self.assertEqual(json.loads(self.project.read_text()), old)

    def test_incompatible_project_does_not_replace_output(self):
        data = template()
        data["substrate"]["reference_depth_mm"] = 0.2
        self.project.write_text(json.dumps(data))
        output = self.folder / "previous.emcraft"
        output.write_text("keep")
        process = self.cli(self.folder, output, "--project", self.project, check=False)
        self.assertNotEqual(process.returncode, 0)
        self.assertIn("reference_depth_mm", process.stderr)
        self.assertEqual(output.read_text(), "keep")

    def test_no_input_can_be_overwritten(self):
        alias = self.folder / "alias.emcraft"
        alias.symlink_to(self.project)
        hardlink = self.folder / "hardlink.gbr"
        hardlink.hardlink_to(self.folder / "top.gbr")
        for output in (
            self.spec,
            self.archive,
            self.project,
            alias,
            hardlink,
            self.folder / "top.gbr",
            self.folder / "board.drl",
        ):
            with self.subTest(output=output):
                before = output.read_bytes()
                source = self.archive if output == self.archive else self.folder
                process = self.cli(
                    source, output, "--project", self.project, check=False
                )
                self.assertNotEqual(process.returncode, 0)
                self.assertIn("overwrite", process.stderr)
                self.assertEqual(output.read_bytes(), before)


class GerberTest(unittest.TestCase):
    def test_project_stack_and_model_must_match(self):
        spec = board()
        geometry = collect(read, spec)
        for key, bad in (
            ("width_mm", 9.99),
            ("height_mm", 6.01),
            ("thickness_mm", 1.6),
            ("reference_depth_mm", 0),
        ):
            project = template()
            project["substrate"][key] = bad
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, key):
                project_from_template(project, spec, geometry)
        with self.assertRaisesRegex(ValueError, "pcb_fdtd"):
            project_from_template(
                dict(template(), model="free_space_pec_dipole"), spec, geometry
            )

    def test_ordered_exposure_clipping_and_plating(self):
        out = collect(read, board())
        self.assertEqual(out["vias_mm"], [[2, 2, 0.6, 0, 1.52], [2, 4, 0.6, 0, 1.52]])
        top, bottom = map(mesh, out["layers"])
        for layer in [top, bottom]:
            self.assertTrue(layer.is_valid)
            self.assertEqual(layer.bounds, (0, 0, 10, 6))
            for x, y, r in [(2, 2, 0.3), (2, 4, 0.3), (8, 3, 0.5)]:
                self.assertAlmostEqual(layer.distance(Point(x, y)), r, delta=0.005)
        self.assertTrue(top.contains(Point(5, 3)))
        self.assertFalse(top.contains(Point(5.6, 3)))
        self.assertTrue(bottom.contains(Point(5.6, 3)))
        self.assertAlmostEqual(
            bottom.area - top.area, math.pi * (1 - 0.3**2), delta=0.02
        )

    def test_holed_flash_does_not_erase_previous_copper(self):
        shape = artwork(
            rs274x("""
%ADD10C,0.4*%
%ADD11C,2X1*%
D10*
X3000Y4000D03*
D11*
X3000Y4000D03*
"""),
            0.005,
        )
        self.assertTrue(shape.contains(Point(3, 4)))
        self.assertFalse(shape.contains(Point(3.3, 4)))
        self.assertTrue(shape.contains(Point(3.7, 4)))

    def test_arc_and_rotated_aperture_macro(self):
        shape = artwork(
            rs274x("""
%ADD10C,0.4*%
%AMTILT*21,1,4,1,0,0,45*%
%ADD11TILT*%
D10*
G75*
X3000Y2000D02*
G03*
X2000Y3000I-1000J0D01*
G01*
D11*
X6000Y6000D03*
"""),
            0.005,
        )
        self.assertTrue(shape.contains(Point(2.71, 2.71)))
        self.assertFalse(shape.contains(Point(1.29, 1.29)))
        self.assertTrue(shape.contains(Point(7, 7)))
        self.assertFalse(shape.contains(Point(7, 5)))
        self.assertAlmostEqual(
            shape.area, 4 + 0.4 * math.pi / 2 + 0.04 * math.pi, delta=0.01
        )

    def test_legacy_modal_requires_previous_draw(self):
        self.assertEqual(
            list(legacy_modal("X10D01*\nG02*\nX20I12J0*"))[-1], "X20I12J0D01*"
        )
        for code in ("X10D02*", "X10D03*", "D11*"):
            with self.subTest(code=code), self.assertRaises(ValueError):
                list(legacy_modal("X10D01*\n" + code + "\nX12*"))

    def test_undeclared_negative_boundary_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "Negative"):
            artwork(rs274x("%IPNEG*%"), 0.01)

    def test_unknown_or_truncated_gerber_is_rejected(self):
        for source in (rs274x("Q42*"), TOP.replace("M02*", "")):
            with self.assertRaisesRegex(ValueError, "Incomplete or ambiguous"):
                artwork(source, 0.01)

    def test_drill_only_through_points(self):
        drill = drill_spec()
        drill.update(
            unit="inch", format=[2, 4], suppressed="trailing", origin_mm=[0, 0]
        )
        drill["tools"]["1"]["diameter_mm"] = 0.254
        self.assertEqual(
            list(drill_points("INCH,LZ\nT1C0.010\nX001Y002\nM30", drill)),
            [(2.54, 5.08, 0.254, True)],
        )
        for bad in ("G91", "G85X3Y4", "R3X3", "M71", "INCH,TZ", "T01C.020", "T03"):
            with self.subTest(command=bad), self.assertRaises(ValueError):
                list(drill_points(bad, drill))

    def test_stack_and_registration_mistakes(self):
        spec = board()
        spec["layers"][1]["depth_mm"] = 0
        with self.assertRaisesRegex(ValueError, "Depths"):
            collect(read, spec)
        spec = board()
        spec["drills"][0]["origin_mm"] = [10, 15]
        with self.assertRaisesRegex(ValueError, "outside board"):
            collect(read, spec)
        spec = board()
        spec["drills"][0]["tools"]["2"]["plated"] = "false"
        with self.assertRaisesRegex(ValueError, "plating"):
            collect(read, spec)


if __name__ == "__main__":
    unittest.main()
