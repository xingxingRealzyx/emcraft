//! Geometry-driven, frequency-response-independent in-plane adaptation.
//! The lattice stays tensor-product. Extra lines apply to a whole strip.
use super::{
    Diagnostics, Pcb, nearest,
    topology::{Gaps, Source, Wall},
};
use crate::pcb::stack::{Layer, edges};
use std::collections::BTreeMap;
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug)]
struct Cut {
    pos: f64,
    boundary: Wall,
    // Projected length of a nearly transverse wall. Short facets of rounded
    // copper and grazing intersections are not treated as parallel slots.
    wall: f64,
}

impl Cut {
    fn keep_wall(&mut self, other: Self) {
        if self.pos == other.pos
            && (other.wall > self.wall
                || (self.wall == other.wall && other.boundary < self.boundary))
        {
            *self = other;
        }
    }
}

#[derive(Clone, Copy)]
struct Span(Cut, Cut);

fn stations(plane: &Plane, d: usize, lines: &[f64], mut visit: impl FnMut(usize, &[Span])) {
    let t = 1 - d;
    let mut rows = vec![Vec::new(); lines.len()];
    let mut cuts = Vec::new();
    for (polygon, &source) in plane.layer.polygons.iter().zip(&plane.origins) {
        let (lo, hi) = polygon
            .outer
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, r), v| {
                (l.min(v[t]), r.max(v[t]))
            });
        let first = lines.partition_point(|&a| a < lo - 1e-8);
        let last = lines.partition_point(|&a| a <= hi + 1e-8);
        for i in first..last {
            let a = lines[i];
            let station = if (a - hi).abs() < 1e-8 {
                a - 1e-8
            } else {
                a + 1e-8
            };
            cuts.clear();
            for (ring, path) in polygon.loops().enumerate() {
                for (edge, (v, w)) in edges(path).enumerate() {
                    if (v[t] <= station) == (w[t] <= station) {
                        continue;
                    }
                    let dt = w[t] - v[t];
                    let slope = (w[d] - v[d]) / dt;
                    let pos = v[d] + (station - v[t]) * slope;
                    let wall = if slope.abs() <= 0.125 { dt.abs() } else { 0. };
                    cuts.push(Cut {
                        pos,
                        wall,
                        boundary: Wall { source, ring, edge },
                    });
                }
            }
            cuts.sort_unstable_by(|a, b| a.pos.total_cmp(&b.pos));
            rows[i].extend(cuts.chunks_exact(2).map(|s| Span(s[0], s[1])));
        }
    }
    // Work on the union. A neighbouring polygon can close a notch, or
    // leave an independent narrow gap between two pieces of copper.
    for (i, row) in rows.iter_mut().enumerate() {
        if row.is_empty() {
            continue;
        }
        row.sort_unstable_by(|a, b| {
            a.0.pos
                .total_cmp(&b.0.pos)
                .then(a.1.pos.total_cmp(&b.1.pos))
        });
        let mut n = 0;
        for k in 1..row.len() {
            let s = row[k];
            if s.0.pos <= row[n].1.pos + 1e-8 {
                row[n].0.keep_wall(s.0);
                row[n].1.keep_wall(s.1);
                if s.1.pos > row[n].1.pos {
                    row[n].1 = s.1;
                }
            } else {
                n += 1;
                row[n] = s;
            }
        }
        visit(i, &row[..=n]);
    }
}

struct Plane {
    layer: Layer,
    origins: Vec<Source>,
}

// Preserve the original indices when an overlay shares a polygon's depth.
fn planes(p: &Pcb) -> Vec<Plane> {
    let mut layers: Vec<Plane> = vec![];
    for (index, layer) in p.artwork().into_iter().enumerate() {
        let origins = (0..layer.polygons.len())
            .map(|id| {
                if index < p.layers.len() {
                    Source::Layers {
                        layer: index,
                        polygon: id,
                    }
                } else if index == p.layers.len() && !p.top_mm.is_empty() {
                    Source::TopMm { rect: id }
                } else {
                    Source::BottomMm { rect: id }
                }
            })
            .collect::<Vec<_>>();
        if let Some(existing) = layers
            .iter_mut()
            .find(|l| l.layer.depth_mm == layer.depth_mm)
        {
            existing.layer.polygons.extend(layer.polygons);
            existing.origins.extend(origins);
        } else {
            layers.push(Plane { layer, origins })
        }
    }
    layers
}

pub(super) fn cell(axis: &[f64], v: f64) -> usize {
    axis.partition_point(|&a| a < v)
        .saturating_sub(1)
        .min(axis.len() - 2)
}

pub(super) fn refine(
    p: &Pcb,
    d: usize,
    h: f64,
    dz: f64,
    axis: &mut Vec<f64>,
    diag: &mut Diagnostics,
) {
    // Sample the input at half-pitch. Rank intervals by how many narrow
    // features would disappear. Never move physical anchors. Constrain
    // the pitch of each split, then check the CFL budget on the final grid.
    let size = [p.substrate.width_mm, p.substrate.height_mm][1 - d];
    let lines: Vec<_> = (0..(size / (h * 0.5)).ceil() as usize)
        .map(|n| (n as f64 + 0.5) * h * 0.5)
        .collect();
    let mut scores = vec![0usize; axis.len() - 1];
    for l in planes(p) {
        stations(&l, d, &lines, |_, spans| {
            for &Span(a, b) in spans {
                let i = cell(axis, 0.5 * (a.pos + b.pos));
                if a.pos > axis[i] && b.pos < axis[i + 1] {
                    // A trace can have no longitudinal Yee line even when
                    // its two transverse endpoints snap to different nodes.
                    scores[i] += if a.wall.min(b.wall) > h { 8 } else { 2 };
                }
            }
            for w in spans.windows(2) {
                let (a, b) = (w[0].1, w[1].0);
                if b.pos - a.pos < h && a.wall.min(b.wall) > h * 0.5 {
                    let i = cell(axis, 0.5 * (a.pos + b.pos));
                    scores[i] += if nearest(axis, a.pos) == nearest(axis, b.pos) {
                        4
                    } else {
                        1
                    };
                }
            }
        });
    }
    for v in &p.vias_mm {
        let i = cell(axis, v[d]);
        if (v[d] - axis[nearest(axis, v[d])]).abs() > v[2] / 4. {
            scores[i] += 2;
        }
    }
    if d == 0 && p.port_width_mm > 0. {
        let i = cell(axis, p.port_mm[d]);
        if p.port_mm[d] > axis[i] + 1e-8 && p.port_mm[d] < axis[i + 1] - 1e-8 {
            scores[i] = usize::MAX;
        }
    }
    let min_pitch = dz.clamp(0.5 * h, 0.66 * h);
    let mut order: Vec<_> = scores
        .iter()
        .enumerate()
        .filter(|&(i, &s)| s > 0 && (axis[i + 1] - axis[i]) / 2. >= min_pitch - 1e-9)
        .collect();
    order.sort_by(|(i, a), (j, b)| b.cmp(a).then(i.cmp(j)));
    // At most 1/12 extra lines on each axis. The main grid checks the
    // actual node and time-step counts again after adaptation.
    let limit = axis.len().div_ceil(12);
    let extra: Vec<_> = order
        .iter()
        .take(limit)
        .map(|&(i, _)| 0.5 * (axis[i] + axis[i + 1]))
        .collect();
    diag.refined_lines += extra.len();
    axis.extend(extra);
    axis.sort_unstable_by(f64::total_cmp);
}

type Key = (usize, usize, usize); // z plane, in-plane vertex, component

#[derive(Debug, serde::Serialize)]
pub(crate) struct Aperture {
    pub depth_mm: f64,
    pub from_mm: [f64; 2],
    pub to_mm: [f64; 2],
    pub pitch_mm: f64,
    pub intrinsic_width_mm: f64,
    pub capacitance_ratio: f64,
    pub reopened: bool,
}
#[derive(Default)]
pub(super) struct Slots {
    edges: BTreeMap<Key, Aperture>,
}

impl Slots {
    pub fn has(&self, k: usize, ij: usize, d: usize) -> bool {
        self.edges.contains_key(&(k, ij, d))
    }

    pub fn build(
        p: &Pcb,
        x: &[f64],
        y: &[f64],
        z: &[f64],
        diag: &mut Diagnostics,
        gaps: &mut Gaps,
    ) -> Self {
        let mut out = Self::default();
        for l in planes(p) {
            let k = nearest(z, -l.layer.depth_mm);
            let height = (z[k + 1] - z[k - 1]) / 2.;
            let via: Vec<_> = p
                .vias_mm
                .iter()
                .filter(|v| v[3] <= l.layer.depth_mm && l.layer.depth_mm <= v[4])
                .collect();
            for (d, axis, other) in [(0, x, y), (1, y, x)] {
                stations(&l, d, other, |line, row| {
                    let u = other[line];
                    let point = |s| if d == 0 { [s, u] } else { [u, s] };
                    let mut prev = None;
                    for w in row.windows(2) {
                        let (a, b) = (w[0].1, w[1].0);
                        let gap = b.pos - a.pos;
                        let mid = (a.pos + b.pos) / 2.;
                        let i = cell(axis, mid);
                        let pitch = axis[i + 1] - axis[i];
                        let (lo, hi) = (nearest(axis, a.pos), nearest(axis, b.pos));
                        let left = nearest(axis, w[0].0.pos);
                        let right = nearest(axis, w[1].1.pos);
                        if gap >= pitch || gap <= 1e-7 || left == lo || right == hi {
                            continue;
                        }
                        let [mx, my] = point(mid);
                        // A drill clearance already filled by its barrel is not a slot.
                        if via
                            .iter()
                            .any(|v| (v[0] - mx).hypot(v[1] - my) <= v[2] / 2. + 1e-8)
                            || (l.layer.depth_mm <= p.substrate.reference_depth_mm
                                && p.shorts_mm
                                    .iter()
                                    .any(|v| (v[0] - mx).abs().max((v[1] - my).abs()) <= v[2] / 2.))
                        {
                            continue;
                        }
                        let closed = lo == hi;
                        // Do not erase an adjacent conductor, create a new
                        // gap beside an already resolved one, or infer the
                        // length of a slot from a curved hole's end chord.
                        if a.wall.min(b.wall) < (pitch * 0.5).max(gap)
                            || i <= left
                            || i + 1 >= right
                            || prev == Some(i.saturating_sub(1))
                            || (!closed && (lo != i || hi != i + 1))
                        {
                            if closed {
                                diag.unresolved_gaps += 1;
                                let reason = if a.wall.min(b.wall) < (pitch * 0.5).max(gap) {
                                    "short_or_sloped_wall"
                                } else if i <= left || i + 1 >= right {
                                    "conductor_at_risk"
                                } else {
                                    "adjacent_slot"
                                };
                                gaps.record(
                                    l.layer.depth_mm,
                                    d,
                                    line,
                                    [a.boundary, b.boundary],
                                    [point(a.pos), point(b.pos)],
                                    (reason, pitch),
                                );
                            }
                            continue;
                        }
                        let ij = if d == 0 {
                            line * x.len() + i
                        } else {
                            i * x.len() + line
                        };
                        // A single open Yee edge already has the fringe
                        // capacitance of a narrower aperture. Add only the
                        // missing part. Never subtract electric energy, which
                        // could invalidate the original CFL bound.
                        let (intrinsic_width_mm, ratio) = slot_correction(pitch, height, gap);
                        out.edges.insert(
                            (k, ij, d),
                            Aperture {
                                depth_mm: l.layer.depth_mm,
                                from_mm: point(a.pos),
                                to_mm: point(b.pos),
                                pitch_mm: pitch,
                                intrinsic_width_mm,
                                capacitance_ratio: ratio,
                                reopened: closed,
                            },
                        );
                        prev = Some(i);
                    }
                });
            }
        }
        out
    }
    pub fn apply(
        self,
        coeff: &mut [[f32; 4]],
        plane: usize,
        diag: &mut Diagnostics,
    ) -> Vec<Aperture> {
        let mut details = Vec::new();
        for ((k, ij, d), slot) in self.edges {
            let c = &mut coeff[k * plane + ij][d];
            if *c == 0. {
                continue;
            } // a via, shorting post or PEC body has precedence
            *c /= slot.capacitance_ratio as f32;
            diag.slot_edges += 1;
            diag.compensated_edges += usize::from(slot.capacitance_ratio > 1.);
            diag.reopened_gaps += usize::from(slot.reopened);
            if details.len() < 512 {
                details.push(slot);
            }
        }
        details
    }
    pub fn compensated(&self) -> bool {
        self.edges.values().any(|s| s.capacitance_ratio > 1.)
    }
}

// Match the constant term of the electrostatic energy of two coplanar
// half-planes to that of the discrete Laplace lattice (infinite uniform
// medium). For a nonuniform grid the local dual height is an approximation.
// See tests/slot_reference/lattice.md for an independent numerical check.
pub(super) fn slot_correction(pitch: f64, height: f64, gap: f64) -> (f64, f64) {
    const EULER_GAMMA: f64 = 0.577_215_664_901_532_9;
    let r = height / pitch;
    let geometric_term = r * r.atan() - 0.5 * (r * r).ln_1p();
    let effective = pitch * (-EULER_GAMMA - geometric_term).exp();
    let add = (effective / gap).ln().max(0.);
    (effective, 1. + 2. * add / (PI * r))
}

// Project the finest grid towards long copper boundaries. Each Lloyd step
// minimizes length-weighted squared normal offset with a bounded trust region.
// Keep physical anchors fixed and protect the existing CFL step and thin slots.
pub(super) fn align(p: &Pcb, d: usize, h: f64, nodes: &mut [f64]) {
    let size = [p.substrate.width_mm, p.substrate.height_mm][d];
    let fixed = |x: f64| {
        let half = if d == 0 { p.port_width_mm * 0.5 } else { 0. };
        x <= 1e-8
            || x >= size - 1e-8
            || ((x - p.port_mm[d]).abs() - half).abs() < 1e-8
            || p.shorts_mm.iter().any(|s| (s[d] - x).abs() < 1e-8)
            || p.environment
                .iter()
                .any(|b| (b.bounds_mm[d] - x).abs() < 1e-8 || (b.bounds_mm[d + 3] - x).abs() < 1e-8)
    };
    let mut weights = vec![(0., 0.); nodes.len()];
    for layer in p.artwork() {
        for poly in &layer.polygons {
            for ring in poly.loops() {
                for (a, b) in edges(ring) {
                    let len = (b[1 - d] - a[1 - d]).abs();
                    if len < h || (b[d] - a[d]).abs() > 1e-8 {
                        continue;
                    }
                    let u = nearest(nodes, a[d]);
                    weights[u].0 += len;
                    weights[u].1 += a[d] * len;
                }
            }
        }
    }
    let old = nodes.to_vec();
    // The cut-line of a via or short must not hop on or off its barrel.
    let floor = old.windows(2).map(|p| p[1] - p[0]).fold(0.72 * h, f64::min);
    for i in 1..nodes.len() - 1 {
        let x = old[i];
        let (weight, moment) = weights[i];
        if fixed(x)
            || weight == 0.
            || p.vias_mm
                .iter()
                .any(|v| (v[d] - x).abs() <= v[2] / 2. + 0.55 * h)
        {
            continue;
        }
        let pitch = (old[i + 1] - x).min(x - old[i - 1]);
        let lo = (nodes[i - 1] + floor).max(x - 0.22 * pitch);
        let hi = (old[i + 1] - floor).min(x + 0.22 * pitch);
        if lo <= hi {
            nodes[i] = (moment / weight).clamp(lo, hi);
        }
    }
}
