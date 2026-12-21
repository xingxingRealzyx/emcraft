"""Static capacitance of strips on the infinite anisotropic rectangular lattice.

The inverse uses only the observed charge and the continuum strip solution.
The proposed large-span expression is evaluated afterwards for comparison.
"""
import argparse
import csv
from math import asin, isclose, log, pi, sin, sqrt
from pathlib import Path
import sys

sys.dont_write_bytecode = True
# Import first so verify sets the numerical libraries to a single CPU thread.
from verify import exact, intrinsic_ratio
import numpy as np
from scipy.integrate import quad
from scipy.linalg import solve
from scipy.optimize import brentq
from scipy.sparse import diags, kronsum
from scipy.sparse.linalg import spsolve

SIZES = (4, 8, 16, 32, 64, 128, 256, 512, 1024)


def green_differences(r, max_nodes):
    """F[j] = G(0,0) - G(j,0), avoiding the divergent constant in 2-D."""
    def factor(t):
        return 1 / sqrt(1 + (r*sin(t/2))**2)

    # The vertical wavenumber was integrated out analytically. Integrate
    # F[j+1] - F[j] with an oscillatory weight to avoid a removable pole.
    jumps = [quad(factor, 0, pi, weight="sin", wvar=j+0.5,
                  epsabs=1e-12, epsrel=1e-12)[0] / (2*pi)
             for j in range(2*max_nodes-1)]
    return np.r_[0., np.cumsum(jumps)]


def capacitance(f, n):
    """One electrode at +1/2 and its antisymmetric image at -1/2."""
    i = np.arange(n)
    a = f[i[:, None]+i+1] - f[np.abs(i[:, None]-i)]
    charge = solve(a, np.full(n, 0.5), assume_a="pos")
    recovered = np.einsum("ij,j->i", a, charge)
    if not np.all(np.isfinite(recovered)) or np.max(np.abs(recovered - 0.5)) > 1e-10:
        raise ArithmeticError("Electrode potential residual too large")
    return float(charge.sum())


def box(r, n, m, grounded):
    """Separate finite network check. Retain both sides in z and mirror in x."""
    def chain(size, mirror=False):
        diag = np.full(size, 2.)
        # First x column sees its own negative voltage across the central
        # edge, giving 2r plus the r conductance to the next column.
        diag[0] = 3. if mirror else 1.
        diag[-1] = 1.
        return diags([-1., diag, -1.], [-1, 0, 1], shape=(size, size))

    lap = kronsum(r*chain(m, True), chain(2*m+1)/r, format="csr")
    voltage = np.zeros((2*m+1, m))
    voltage[m, :n] = 0.5
    free = voltage == 0
    if grounded:
        free[[0, -1], :] = False
        free[:, -1] = False
    v, u = voltage.ravel(), free.ravel()
    v[u] = spsolve(lap[u][:, u], (-lap @ v)[u])
    return float((lap @ v).reshape(voltage.shape)[m, :n].sum())


def check_boundaries(r, reference):
    previous = float("inf")
    for m in (12, 24, 48, 96):
        lower = box(r, SIZES[0], m, False)
        upper = box(r, SIZES[0], m, True)
        if not lower < reference < upper or upper-lower >= previous:
            raise ArithmeticError("Finite-domain checks failed to bracket infinite solution")
        previous = upper-lower
        print(f"r={r:g}  box={m:2d}  open={lower:.8f}  infinite={reference:.8f}  grounded={upper:.8f}")


def run():
    for r in (0.5, 1., 1.5, 2.):
        f = green_differences(r, max(SIZES))
        if not isclose(f[1], asin(r/sqrt(1+r*r))/(pi*r), abs_tol=1e-12):
            raise ArithmeticError("Nearest-neighbour Green difference failed")
        last = None
        for n in SIZES:
            span = 2*n-1
            c = capacitance(f, n)
            # At fixed outer span, exact(k) decreases continuously from
            # infinity to zero for k = gap/span in (0,1).
            width = brentq(lambda g: exact(g/span)-c, 1e-10, span-1e-10, xtol=1e-13)
            if last is None:
                check_boundaries(r, c)
                extrapolated = None
            else:
                d0, g0 = last
                extrapolated = (span*width - d0*g0)/(span-d0)
            last = span, width
            predicted = intrinsic_ratio(r)
            row = dict(r=r, nodes_per_strip=n, span_over_pitch=span, lattice_c_over_eps=c,
                       inferred_g_over_pitch=width, extrapolated_g_over_pitch=extrapolated,
                       predicted_g_over_pitch=predicted, width_difference=width-predicted)
            # A single added capacitance directly across two fixed-potential
            # nodes adds exactly its own value to the net static capacitance.
            for gap, label in ((0.125, "eighth"), (0.5, "half")):
                target = exact(gap/span)
                added = 2/pi * max(0, log(predicted/gap))
                row[label+"_raw_error_pct"] = 100*(c/target-1)
                row[label+"_corrected_error_pct"] = 100*((c+added)/target-1)
            yield row
        print(f"r={r:g}  inferred={width:.10f}  extrapolated={extrapolated:.10f}  "
              f"candidate={predicted:.10f}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dest", type=Path, default=Path(__file__).resolve().parent)
    args = parser.parse_args()
    rows = list(run())
    args.dest.mkdir(exist_ok=True, parents=True)
    with (args.dest / "lattice.csv").open("w", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        for row in rows:
            writer.writerow({k: round(v, 11) if isinstance(v, float) else v for k, v in row.items()})
