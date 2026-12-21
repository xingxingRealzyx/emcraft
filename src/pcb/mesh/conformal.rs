//! Full-face contour FDTD in edge-voltage variables. For a cut E edge
//! store the average along the *whole* edge. This folds its open fraction
//! into Ampère's law, leaving the Faraday stencil and the CFL bound intact.
use super::{Pcb, Vec4, adaptive::Slots, nearest};
use crate::pcb::Layer;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default, Debug, serde::Serialize)]
pub struct Diagnostics {
    pub cut_edges_xyz: [usize; 3],
    pub retained_pec_edges: usize,
    pub trimmed_edges: usize,
    pub slot_edges: usize,
    pub min_open_fraction: f64,
    pub max_covered_length_mm: f64,
    pub foil_width_edges: usize,
}

type Span = [f64; 2];
type Rows = Vec<Vec<Span>>;
const EPS: f64 = 1e-10;

// Same half-open vertex rule as the artwork scan converter. Evaluate line
// intersections at the actual coordinate, even on the final outer boundary.
fn artwork(layers: &[Layer], d: usize, lines: &[f64]) -> Rows {
    let mut rows = vec![vec![]; lines.len()];
    let mut cuts = vec![];
    for poly in layers.iter().flat_map(|l| &l.polygons) {
        let t = 1 - d;
        let (lo, hi) = poly
            .outer
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
                (a.min(p[t]), b.max(p[t]))
            });
        let first = lines.partition_point(|&x| x < lo - EPS);
        let last = lines.partition_point(|&x| x <= hi + EPS);
        for i in first..last {
            let u = lines[i];
            let upper = (u - hi).abs() < EPS;
            let before = |v: f64| if upper { v < u - EPS } else { v <= u + EPS };
            cuts.clear();
            for ring in poly.loops() {
                for (a, b) in crate::pcb::stack::edges(ring) {
                    if before(a[t]) != before(b[t]) {
                        let w = ((u - a[t]) / (b[t] - a[t])).clamp(0., 1.);
                        cuts.push(a[d] + w * (b[d] - a[d]));
                    }
                }
            }
            cuts.sort_unstable_by(f64::total_cmp);
            rows[i].extend(cuts.chunks_exact(2).map(|s| [s[0], s[1]]));
        }
    }
    rows
}

fn merge(row: &mut Vec<Span>) {
    row.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    let mut n = 0;
    for i in 0..row.len() {
        let [a, b] = row[i];
        if b <= a + EPS {
            continue;
        }
        if n > 0 && a <= row[n - 1][1] + EPS {
            row[n - 1][1] = b.max(row[n - 1][1]);
        } else {
            row[n] = [a, b];
            n += 1;
        }
    }
    row.truncate(n);
}

// Only the first and last cell of each interval can be partially covered.
// Sum disjoint pieces in the same edge before computing its voltage.
fn partial(axis: &[f64], row: &mut Vec<Span>, mut emit: impl FnMut(usize, f64, u8)) {
    merge(row);
    let mut last = None;
    let flush = |i: usize, length: f64, side: u8, emit: &mut dyn FnMut(usize, f64, u8)| {
        let pitch = axis[i + 1] - axis[i];
        if length > EPS && length < pitch - EPS {
            emit(i, length, side);
        }
    };
    for &[a, b] in row.iter() {
        let start = super::adaptive::cell(axis, a);
        let end = super::adaptive::cell(axis, b);
        for i in std::iter::once(start).chain((end != start).then_some(end)) {
            let length = b.min(axis[i + 1]) - a.max(axis[i]);
            if length <= EPS {
                continue;
            }
            let side = u8::from(a <= axis[i] + EPS) | (u8::from(b >= axis[i + 1] - EPS) << 1);
            if let Some((j, len, flags)) = last {
                if i == j {
                    last = Some((i, length + len, side | flags));
                    continue;
                }
                flush(j, len, flags, &mut emit);
            }
            last = Some((i, length, side));
        }
    }
    if let Some((i, len, flags)) = last {
        flush(i, len, flags, &mut emit);
    }
}

struct Cut {
    key: usize,
    host: f32,
    length: f64,
    open: f64,
    side: u8,
}

#[derive(Default)]
pub(super) struct Contour {
    cuts: Vec<Cut>,
    widths: HashMap<usize, f64>,
    pins: HashSet<usize>,
}

fn midpoints(a: &[f64]) -> Vec<f64> {
    a.windows(2).map(|v| 0.5 * (v[0] + v[1])).collect()
}

impl Contour {
    // Retain the dielectric gain of each cut before the binary connectivity
    // pass. This permits removing protruding end stubs without losing loss data.
    pub fn build(p: &Pcb, axes: [&[f64]; 3], coeff: &[Vec4], finite: bool) -> Self {
        let [x, y, z] = axes;
        let plane = x.len() * y.len();
        let mut out = Self::default();
        let node =
            |q: [f64; 2], k: usize| k * plane + nearest(y, q[1]) * x.len() + nearest(x, q[0]);
        for c in &p.components {
            for q in [c.a_mm, c.b_mm] {
                out.pins.insert(node(q, nearest(z, -c.depth_mm)));
            }
        }
        let [px, py] = p.port_mm;
        for k in [nearest(z, 0.), nearest(z, -p.substrate.reference_depth_mm)] {
            let a = node([px - p.port_width_mm / 2., py], k);
            let b = node([px + p.port_width_mm / 2., py], k);
            out.pins.extend(a..=b);
        }
        let mut layers = BTreeMap::<usize, Vec<Layer>>::new();
        for l in p.artwork() {
            layers.entry(nearest(z, -l.depth_mm)).or_default().push(l);
        }
        let low = nearest(z, -p.substrate.thickness_mm);
        for (k, &level) in z.iter().enumerate().take(nearest(z, 0.) + 1).skip(low) {
            let sheets = layers.get(&k).map_or(&[][..], Vec::as_slice);
            let depth = -level;
            for d in 0..2 {
                let (axis, lines) = (axes[d], axes[1 - d]);
                let index = |i: usize, j: usize| {
                    k * plane
                        + if d == 0 {
                            j * x.len() + i
                        } else {
                            i * x.len() + j
                        }
                };
                let mut rows = artwork(sheets, d, lines);
                // Analytic chords of the solid PEC via barrels, including
                // intermediate Z planes, and the square shorting posts.
                let mut add = |center: [f64; 2], r: f64, circle: bool| {
                    let (u, v) = (center[d], center[1 - d]);
                    let first = lines.partition_point(|a| *a < v - r);
                    let last = lines.partition_point(|a| *a <= v + r);
                    for j in first..last {
                        let h = if circle {
                            (r * r - (lines[j] - v).powi(2)).max(0.).sqrt()
                        } else {
                            r
                        };
                        rows[j].push([u - h, u + h]);
                    }
                };
                for &[a, b, diam, from, to] in &p.vias_mm {
                    if depth >= from - EPS && depth <= to + EPS {
                        add([a, b], diam / 2., true);
                    }
                }
                if depth <= p.substrate.reference_depth_mm + EPS {
                    for &[a, b, w] in &p.shorts_mm {
                        add([a, b], w / 2., false);
                    }
                }
                for (j, row) in rows.iter_mut().enumerate() {
                    partial(axis, row, |i, length, side| {
                        let q = index(i, j);
                        if coeff[q][d] > 0. {
                            out.cuts.push(Cut {
                                key: 2 * q + d,
                                host: coeff[q][d],
                                length,
                                open: 1. - length / (axis[i + 1] - axis[i]),
                                side,
                            });
                        }
                    });
                }
                if finite && !sheets.is_empty() {
                    // The width of a current-carrying edge is bounded by
                    // the dual lines. Integrate across that width at mid-edge.
                    let dual = midpoints(lines);
                    let mut widths = artwork(sheets, 1 - d, &midpoints(axis));
                    for (i, row) in widths.iter_mut().enumerate() {
                        partial(&dual, row, |j, length, _| {
                            let width = length / (dual[j + 1] - dual[j]);
                            out.widths.insert(2 * index(i, j + 1) + d, width);
                        });
                    }
                }
            }
        }
        out.cuts.sort_unstable_by_key(|v| v.key);
        out
    }

    // A snapped conductor ending outside the physical metal may be shortened
    // only at a leaf, away from pins and slots, with a surviving solid anchor.
    fn leaf(&self, c: &Cut, coeff: &[Vec4], nx: usize, plane: usize, slots: &Slots) -> bool {
        let (i, d) = (c.key / 2, c.key % 2);
        let strides = [1, nx, plane];
        let s = strides[d];
        let (anchor, tip) = match c.side {
            1 => (i, i + s),
            2 => (i + s, i),
            _ => return false,
        };
        if self.pins.contains(&tip) {
            return false;
        }
        let mut support = false;
        for (t, h) in strides.into_iter().enumerate() {
            for j in [tip, tip - h] {
                if j == i && t == d {
                    continue;
                }
                if coeff[j][t] <= 0. || (t < 2 && slots.has(j / plane, j % plane, t)) {
                    return false;
                }
            }
            for j in [anchor, anchor - h] {
                if coeff[j][t] <= 0.
                    && (t == 2
                        || self
                            .cuts
                            .binary_search_by_key(&(2 * j + t), |v| v.key)
                            .is_err())
                {
                    support = true;
                }
            }
        }
        support
    }

    pub fn apply(
        self,
        coeff: &mut [Vec4],
        nx: usize,
        plane: usize,
        slots: &Slots,
        diagnostics: &mut Option<Diagnostics>,
    ) -> HashMap<usize, f64> {
        let mut report = Diagnostics {
            min_open_fraction: 1.,
            ..Default::default()
        };
        let mut update = vec![];
        for c in &self.cuts {
            let (i, d) = (c.key / 2, c.key % 2);
            if slots.has(i / plane, i % plane, d) {
                report.slot_edges += 1;
                continue;
            }
            if coeff[i][d] <= 0. {
                if !self.leaf(c, coeff, nx, plane, slots) {
                    report.retained_pec_edges += 1;
                    continue;
                }
                report.trimmed_edges += 1;
            }
            report.cut_edges_xyz[d] += 1;
            report.min_open_fraction = report.min_open_fraction.min(c.open);
            report.max_covered_length_mm = report.max_covered_length_mm.max(c.length);
            update.push((i, d, c.host * c.open as f32));
        }
        // Batch the updates so trimming decisions are order independent.
        for (i, d, gain) in update {
            coeff[i][d] = gain;
        }
        let mut widths = self.widths;
        widths.retain(|k, _| coeff[*k / 2][*k % 2] < 0.);
        report.foil_width_edges = widths.len();
        *diagnostics = Some(report);
        widths
    }
}

#[cfg(test)]
mod tests {
    use super::super::Grid;
    use super::*;
    use crate::pcb::{Mesh, Polygon, Precision};
    use num_complex::Complex64;

    fn patch() -> Pcb {
        let mut p: Pcb =
            serde_json::from_str(include_str!("../../../examples/patch.emcraft")).unwrap();
        p.precision = Some(Precision::default());
        p.substrate.er = 1.;
        p.substrate.loss_tangent = 0.;
        p
    }

    #[test]
    fn overlap_and_disjoint_islands_are_integrated_once() {
        let mut spans = vec![[1.5, 2.3], [1.9, 2.4], [2.6, 3.7], [0., 1.]];
        let mut cells = vec![];
        partial(&[0., 1., 2., 3., 4.], &mut spans, |i, l, s| {
            cells.push((i, l, s))
        });
        assert_eq!(cells.len(), 3);
        for ((i, l, s), (a, b, c)) in cells
            .into_iter()
            .zip([(1, 0.5, 2), (2, 0.8, 3), (3, 0.7, 1)])
        {
            assert!(i == a && s == c && (l - b).abs() < 1e-12);
        }
    }

    #[test]
    fn oblique_outline_and_hole_modify_voltage_with_no_spurious_loss() {
        let mut p = patch();
        p.top_mm.clear();
        p.layers.push(Layer {
            name: "foil".into(),
            depth_mm: 0.,
            polygons: vec![Polygon {
                outer: vec![[3., 2.], [11.31, 2.], [11.55, 14.], [3., 14.]],
                holes: vec![vec![[7.52, 6.], [9.63, 6.], [9.51, 10.], [7.39, 10.]]],
            }],
        });
        let g = Grid::new(&p).unwrap();
        let [x, y, _] = &g.axes;
        let j = nearest(y, 8.);
        let mut samples = vec![];
        for (u, opens_right) in [(7.455, true), (9.57, false), (11.43, true)] {
            let i = super::super::adaptive::cell(x, u);
            let q = (g.cfg.high as usize * y.len() + j) * x.len() + i;
            let open = if opens_right { x[i + 1] - u } else { u - x[i] };
            let f = open / (x[i + 1] - x[i]);
            let c = f64::from(g.coeff[q][0]);
            assert!((c - f).abs() < 1e-6, "at {u}, got {c} expected {f}");
            assert_eq!(g.extra_loss[q][0], 1.);
            samples.push((c, f));
        }
        assert!(g.diagnostics.conformal.as_ref().unwrap().trimmed_edges > 0);
        // Insert the measured coefficient into an independent 1D Yee line.
        // At Courant number 1 a right-going pulse translates one cell per step.
        // A single cut edge is an excess shunt capacitance (1/f-1) in cell units.
        let (gain, f) = samples
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        let pulse = |i: usize| (-0.5 * ((i as f64 - 260.) / 4.).powi(2)).exp();
        let mut e: Vec<_> = (0..1025).map(pulse).collect();
        let mut h: Vec<_> = (1..1025).map(pulse).collect();
        let mut values = vec![];
        for n in 0..480 {
            values.push((e[512], pulse(512 - n)));
            for i in 0..1024 {
                h[i] -= e[i + 1] - e[i];
            }
            for i in 1..1024 {
                e[i] -= (h[i] - h[i - 1]) * if i == 512 { gain } else { 1. };
            }
        }
        for omega in [0.05_f64, 0.2, 0.4] {
            let sum = |incident: bool| {
                values
                    .iter()
                    .enumerate()
                    .map(|(n, &(value, input))| {
                        Complex64::from_polar(
                            if incident { input } else { value },
                            -(n as f64) * omega,
                        )
                    })
                    .sum::<Complex64>()
            };
            let expected = Complex64::new(1., (1. / f - 1.) * (omega / 2.).tan()).inv();
            assert!((sum(false) / sum(true) - expected).norm() < 1e-6);
        }
    }

    #[test]
    fn round_barrel_has_true_chord_and_a_through_connection() {
        let mut p = patch();
        p.mesh = Mesh::Fine;
        let (cx, cy, r) = (9.04, 8.08, 0.625);
        p.vias_mm.push([cx, cy, 2. * r, 0., 1.]);
        let g = Grid::new(&p).unwrap();
        let [x, y, z] = &g.axes;
        let j = nearest(y, 8.);
        let k = nearest(z, -0.5);
        let edge = cx + (r * r - (y[j] - cy).powi(2)).sqrt();
        let i = super::super::adaptive::cell(x, edge);
        let at = |u| (k * y.len() + j) * x.len() + u;
        let f = (x[i + 1] - edge) / (x[i + 1] - x[i]);
        assert!((f64::from(g.coeff[at(i)][0]) - f).abs() < 1e-6);
        assert_eq!(g.coeff[at(nearest(x, cx))][2], 0.);
    }

    #[test]
    fn thin_slot_keeps_its_independent_quasistatic_correction() {
        let mut p = patch();
        p.substrate.thickness_mm = 0.2;
        p.substrate.reference_depth_mm = 0.2;
        p.top_mm = vec![[2., 2., 7.52, 14.], [7.54, 2., 13., 14.]];
        let g = Grid::new(&p).unwrap();
        let [x, y, _] = &g.axes;
        let slot = g
            .apertures
            .iter()
            .find(|a| a.capacitance_ratio > 1.)
            .unwrap();
        let i = super::super::adaptive::cell(x, 7.53);
        let j = nearest(y, slot.from_mm[1]);
        let u = (g.cfg.high as usize * y.len() + j) * x.len() + i;
        assert!((f64::from(g.coeff[u][0]) * slot.capacitance_ratio - 1.).abs() < 1e-6);
        assert!(g.diagnostics.conformal.as_ref().unwrap().slot_edges > 0);
    }

    #[test]
    fn lossless_yee_cavity_conserves_energy_with_an_oblique_edge() {
        let mut p = patch();
        p.layers.push(Layer {
            name: "triangle".into(),
            depth_mm: 0.,
            polygons: vec![Polygon {
                outer: vec![[12., 3.], [15.27, 6.41], [13.08, 12.8]],
                holes: vec![],
            }],
        });
        let g = Grid::new(&p).unwrap();
        let [x, y, _] = &g.axes;
        let (nx, ny) = (x.len(), y.len());
        let (a, b) = (nearest(x, 0.), nearest(x, 16.));
        let (l, r) = (nearest(y, 0.), nearest(y, 16.));
        let cdt = 0.97 / (1. / g.min_step[0].powi(2) + 1. / g.min_step[1].powi(2)).sqrt();
        let mut hz = vec![0.; nx * ny];
        let mut ex = hz.clone();
        let mut ey = hz.clone();
        hz[nearest(y, 14.) * nx + nearest(x, 14.)] = 1.;
        let cells = &g.coeff[(g.cfg.high as usize) * nx * ny..];
        let mut reference = None;
        let mut active = false;
        // Closed rectangular walls outside the actual cut-cell region. Check
        // the staggered leapfrog invariant before each electric half-step.
        for _ in 0..600 {
            let mut energy = 0.;
            for j in l..r {
                let dy = y[j + 1] - y[j];
                for i in a..b {
                    let q = j * nx + i;
                    let dx = x[i + 1] - x[i];
                    let old = hz[q];
                    hz[q] += cdt * ((ex[q + nx] - ex[q]) / dy - (ey[q + 1] - ey[q]) / dx);
                    energy += dx * dy * old * hz[q];
                }
            }
            for j in l..r {
                for i in a..b {
                    let q = j * nx + i;
                    let (u, v) = (f64::from(cells[q][0]), f64::from(cells[q][1]));
                    if j > l && u > 0. {
                        let dy = (y[j + 1] - y[j - 1]) / 2.;
                        energy += ex[q] * ex[q] * (x[i + 1] - x[i]) * dy / u;
                        ex[q] += cdt * u * (hz[q] - hz[q - nx]) / dy;
                        active |= u < 1. && ex[q].abs() > 1e-6;
                    }
                    if i > a && v > 0. {
                        let dx = (x[i + 1] - x[i - 1]) / 2.;
                        energy += ey[q] * ey[q] * (y[j + 1] - y[j]) * dx / v;
                        ey[q] -= cdt * v * (hz[q] - hz[q - 1]) / dx;
                        active |= v < 1. && ey[q].abs() > 1e-6;
                    }
                }
            }
            let start = *reference.get_or_insert(energy);
            assert!((energy / start - 1.).abs() < 1e-10);
        }
        assert!(active);
    }

    #[test]
    fn refines_axes_only_once_and_uses_series_capacitance_after_foil_intrusion() {
        let mut p: Pcb =
            serde_json::from_str(include_str!("../../../examples/laminated-patch.emcraft"))
                .unwrap();
        p.precision = Some(Precision::default());
        p.mesh = Mesh::Standard;
        let f = p.fabrication.as_mut().unwrap();
        for d in &mut f.dielectrics {
            d.loss_tangent = 0.;
        }
        let g = Grid::new(&p).unwrap();
        let h = Grid::refined(&p, &[vec![], vec![], vec![-0.75, -0.75 + 1e-11, -0.25]]).unwrap();
        assert_eq!(g.cfg.nz + 2, h.cfg.nz);
        assert!(h.dt < g.dt);
        for grid in [g, h] {
            let [x, y, z] = &grid.axes;
            let i = nearest(x, 8.);
            let j = nearest(y, 8.);
            let inv: f64 = (nearest(z, -1.)..nearest(z, 0.))
                .map(|k| {
                    let index = (k * y.len() + j) * x.len() + i;
                    (z[k + 1] - z[k]) * f64::from(grid.coeff[index][2])
                })
                .sum();
            let expected = (0.5 - 0.035) / 4.1 + 0.5 / 4.5;
            assert!((inv - expected).abs() < 1e-7);
            assert!(
                grid.diagnostics
                    .conformal
                    .as_ref()
                    .unwrap()
                    .foil_width_edges
                    > 0
            );
            for (c, a) in grid.coeff.iter().zip(&grid.extra_loss) {
                assert!(c[..3].iter().all(|v| (0.0..=1.).contains(v)));
                assert!(a[..3].iter().all(|v| v.abs() <= 1.));
            }
        }
    }
}
