"""Extract a sweep or a polar cut from nec2c 1.3.1 output into a CSV fixture."""

import argparse
import csv
import math
import sys
from pathlib import Path


def samples(path):
    lines = path.read_text(encoding="ascii").splitlines()
    frequency = impedance = None
    for i, line in enumerate(lines):
        if "FREQUENCY :" in line:
            frequency = float(line.split()[2])
            impedance = None
        elif "ANTENNA INPUT PARAMETERS" in line:
            impedance = complex(*map(float, lines[i + 3].split()[6:8]))
        elif line.lstrip().startswith("DEGREES   DEGREES"):
            if frequency is None or impedance is None:
                raise ValueError("Missing frequency or impedance")
            # The polarization field is empty at the nulls. Read the numeric
            # columns before that field to include theta=0 and 180 as well.
            for j in range(i + 1, len(lines)):
                fields = lines[j].split()
                if not fields or fields[0] == "DATA":
                    break
                theta, phi, _, _, gain = map(float, fields[:5])
                if phi != 0:
                    raise ValueError("Expected phi=0 degrees")
                yield frequency, impedance, theta, gain


def extract(path, angle):
    rows = []
    for mhz, z, theta, gain in samples(path):
        if not all(math.isfinite(x) for x in (mhz, z.real, z.imag, theta, gain)):
            raise ValueError("Non-finite value in reference data")
        if angle:
            if mhz != 2450:
                raise ValueError("Expected a single polar cut at 2450 MHz")
            rows.append((f"{theta:.2f}", f"{gain:.2f}"))
        else:
            if theta != 90:
                raise ValueError("Expected broadside gain at theta=90 degrees")
            gamma = (z - 50) / (z + 50)
            s11_db = 20 * math.log10(abs(gamma))
            rows.append((mhz, z.real, z.imag, gain, round(s11_db, 5)))
    expected = range(181) if angle else range(2200, 2701, 5)
    if [float(row[0]) for row in rows] != list(expected):
        raise ValueError(f"Expected axis {expected}")
    return rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    parser.add_argument("--angle", action="store_true", help="extract theta=0..180")
    args = parser.parse_args()
    data = extract(args.input, args.angle)
    writer = csv.writer(sys.stdout, lineterminator="\n")
    if args.angle:
        writer.writerow(["theta_deg", "total_dbi"])
    else:
        writer.writerow(["frequency_mhz", "r_ohm", "x_ohm", "broadside_dbi", "s11_db_50ohm"])
    writer.writerows(data)
