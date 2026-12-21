//! In-plane refinement proposals from the actual rasterization defects.
//! Only the geometry and the current grid are inputs. A proposal is never a
//! repair until the complete grid has been rebuilt and independently audited.
use super::super::{Grid, Pcb, nearest};
use crate::pcb::Polygon;
use serde::Serialize;

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy, Serialize)]
pub(crate) struct Risks {
    pub missing: usize,
    pub disconnected: usize,
    pub shared_nodes: usize,
    pub unresolved_gaps: usize,
    pub subcell_vias: usize,
}

impl Risks {
    pub fn clear(self) -> bool {
        self == Self::default()
    }

    pub fn worsens(self, old: Self) -> bool {
        self.missing > old.missing
            || self.disconnected > old.disconnected
            || self.shared_nodes > old.shared_nodes
            || self.unresolved_gaps > old.unresolved_gaps
            || self.subcell_vias > old.subcell_vias
    }
}

#[derive(Default, Debug, Serialize)]
pub(crate) struct Repair {
    pub before: Risks,
    #[serde(skip)]
    pub grid: [usize; 3],
    #[serde(skip)]
    min_pitch: [f64; 2],
    pub budget: [usize; 2],
    pub proposed_mm: [Vec<f64>; 2],
    pub protected_cells: [usize; 2],
    pub pitch_limited_cells: [usize; 2],
    pub truncated_evidence: bool,
}

impl Repair {
    // Fill the unused part of each in-plane budget with the highest-ranked
    // field marks that don't create a new sub-minimum child interval.
    pub(crate) fn combine(&self, fields: &[Vec<f64>; 3]) -> [Vec<f64>; 2] {
        std::array::from_fn(|d| {
            let mut all = self.proposed_mm[d].clone();
            for &x in &fields[d] {
                if all.len() >= self.budget[d] {
                    break;
                }
                if all
                    .iter()
                    .all(|v| (x - v).abs() >= self.min_pitch[d] - 1e-9)
                {
                    all.push(x);
                }
            }
            all
        })
    }
}

// One proposal per candidate coordinate. High priority marks target
// collapsed features. Lower priority marks bisect neighbouring cells
// where preserving the feature needs more than one refinement.
struct Axis<'a> {
    grid: &'a Grid,
    d: usize,
    lo: usize,
    hi: usize,
    floor: f64,
    candidates: Vec<(u8, f64)>,
    protected: Vec<bool>,
    narrow: Vec<bool>,
}

impl<'a> Axis<'a> {
    fn new(grid: &'a Grid, d: usize, size: f64) -> Self {
        let axis = &grid.axes[d];
        let (lo, hi) = (nearest(axis, 0.), nearest(axis, size));
        let width = axis[lo..=hi]
            .windows(2)
            .map(|w| w[1] - w[0])
            .fold(0., f64::max);
        // Same minimum child pitch as a field-driven midpoint split.
        let floor = 0.275 * width.min(2. * grid.min_step[d]);
        Self {
            grid,
            d,
            lo,
            hi,
            floor,
            candidates: vec![],
            protected: vec![false; axis.len()],
            narrow: vec![false; axis.len()],
        }
    }

    fn mark(&mut self, target: f64, priority: u8) {
        let axis = &self.grid.axes[self.d];
        let i = super::super::adaptive::cell(axis, target);
        if !(self.lo..self.hi).contains(&i) || (axis[nearest(axis, target)] - target).abs() < 1e-8 {
            return;
        }
        if self.grid.at_drive(self.d, i) {
            self.protected[i] = true;
            return;
        }
        let a = axis[i] + self.floor;
        let b = axis[i + 1] - self.floor;
        if a > b {
            self.narrow[i] = true;
            return;
        }
        self.candidates.push((priority, target.clamp(a, b)));
    }

    fn bisect_neighbours(&mut self, pos: f64) {
        let a = &self.grid.axes[self.d];
        let i = nearest(a, pos);
        if i > self.lo {
            self.mark((a[i - 1] + a[i]) * 0.5, 1);
        }
        if i < self.hi {
            self.mark((a[i] + a[i + 1]) * 0.5, 1);
        }
    }

    // A missing trace needs a longitudinal line inside it. A tiny island
    // can additionally need a second line along the perpendicular direction
    // before it owns even one nonzero electric edge.
    fn metal(&mut self, a: f64, b: f64) {
        let x = &self.grid.axes[self.d];
        let mid = 0.5 * (a + b);
        let node = x[nearest(x, mid)];
        if node < a || node > b {
            self.mark(mid, 4);
        }
        if nearest(x, a) == nearest(x, b) {
            self.mark(if node < mid { b } else { a }, 3);
        }
    }

    fn polygon(&mut self, poly: &Polygon, bounds: [[f64; 2]; 2]) {
        let d = self.d;
        let t = 1 - d;
        let [lo, hi] = bounds;
        self.metal(lo[d], hi[d]);
        let mut cuts = vec![];
        let y = &self.grid.axes[t];
        // Include cells that only partly intersect the source. Taking the
        // midpoint of the clipped strip catches islands between Yee lines.
        let first = super::super::adaptive::cell(y, lo[t]);
        let last = super::super::adaptive::cell(y, hi[t]);
        for j in first..=last {
            let (a, b) = (lo[t].max(y[j]), hi[t].min(y[j + 1]));
            if b - a <= 1e-8 {
                continue;
            }
            poly.cuts(d, 0.5 * (a + b), &mut cuts);
            for span in cuts.chunks_exact(2) {
                self.metal(span[0], span[1]);
            }
        }
    }

    fn ranked(mut self, budget: usize) -> Vec<f64> {
        // Repeated requests for the same line catch long thin traces.
        self.candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut rank: Vec<(u8, usize, f64)> = vec![];
        for (score, x) in self.candidates {
            if let Some(last) = rank.last_mut()
                && (last.2 - x).abs() < 1e-8
            {
                last.0 = last.0.max(score);
                last.1 += 1;
            } else {
                rank.push((score, 1, x));
            }
        }
        rank.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.total_cmp(&b.2)));
        let mut lines: Vec<f64> = vec![];
        for (_, _, x) in rank {
            if lines.len() >= budget {
                break;
            }
            if lines.iter().all(|y| (x - y).abs() >= self.floor - 1e-9) {
                lines.push(x);
            }
        }
        lines
    }
}

impl Grid {
    pub(crate) fn risks(&self) -> Risks {
        let mut r = Risks {
            unresolved_gaps: self.diagnostics.unresolved_gaps,
            subcell_vias: self.diagnostics.subcell_vias,
            ..Risks::default()
        };
        for layer in &self.connectivity {
            let [missing, shared, split] = layer.counts();
            r.missing += missing;
            r.shared_nodes += shared;
            r.disconnected += split;
        }
        r
    }

    pub(crate) fn repair_plan(&self, p: &Pcb, fraction: f64) -> Repair {
        let mut plan = Repair {
            before: self.risks(),
            grid: self.axes.each_ref().map(Vec::len),
            ..Repair::default()
        };
        if plan.before.clear() {
            return plan;
        }
        plan.truncated_evidence = self.topology.omitted_scanlines > 0;
        for (d, size) in [p.substrate.width_mm, p.substrate.height_mm]
            .into_iter()
            .enumerate()
        {
            let mut axis = Axis::new(self, d, size);
            for layer in &self.topology.layers {
                let loc = &layer.locations;
                plan.truncated_evidence |= loc.omitted_pairs > 0 || loc.omitted_polygons > 0;
                for m in &loc.missing {
                    axis.polygon(
                        &p.layers[layer.layer].polygons[m.polygon],
                        m.source_bounds_mm,
                    );
                }
                for s in &loc.split {
                    plan.truncated_evidence |= s.components.len() < s.component_count;
                    axis.polygon(
                        &p.layers[layer.layer].polygons[s.polygon],
                        s.source_bounds_mm,
                    );
                    for extent in &s.components {
                        for v in extent.bounds_mm {
                            axis.bisect_neighbours(v[d]);
                        }
                    }
                }
                for contact in &loc.shared {
                    for v in contact.nodes.bounds_mm {
                        axis.bisect_neighbours(v[d]);
                    }
                }
            }
            for slot in &self.topology.unresolved {
                if slot.axis != ["x", "y"][d] {
                    continue;
                }
                let t = 1 - d;
                let ys = &self.axes[t];
                let x = &self.axes[d];
                // The two source walls of a run are straight facets. Replay
                // their intersections on the actual nonuniform scanlines.
                let start = slot.first_mm[0][t];
                let end = slot.last_mm[0][t];
                for &y in &ys[nearest(ys, start)..=nearest(ys, end)] {
                    let f = if start == end {
                        0.
                    } else {
                        (y - start) / (end - start)
                    };
                    let [a, b] = [0, 1].map(|k| {
                        slot.first_mm[k][d] + f * (slot.last_mm[k][d] - slot.first_mm[k][d])
                    });
                    let node = x[nearest(x, a)];
                    if nearest(x, a) == nearest(x, b) {
                        // A midpoint alone can snap BOTH walls to the new node.
                        // Insert the more distant wall first to separate them.
                        axis.mark(
                            if (a - node).abs() > (b - node).abs() {
                                a
                            } else {
                                b
                            },
                            2,
                        );
                    }
                }
            }
            for v in &p.vias_mm {
                let delta = |i: usize| self.axes[i][nearest(&self.axes[i], v[i])] - v[i];
                if delta(0).hypot(delta(1)) > v[2] * 0.5 + 1e-9 {
                    axis.mark(v[d], 3);
                }
            }
            plan.min_pitch[d] = axis.floor;
            plan.budget[d] = ((axis.hi - axis.lo) as f64 * fraction / 100.).ceil() as usize;
            plan.protected_cells[d] = axis.protected.iter().filter(|&&v| v).count();
            plan.pitch_limited_cells[d] = axis.narrow.iter().filter(|&&v| v).count();
            plan.proposed_mm[d] = axis.ranked(plan.budget[d]);
        }
        plan
    }
}
