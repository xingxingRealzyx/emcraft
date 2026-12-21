//! Local evidence guides refinement. Only complete counts decide pass/fail.
mod repair;
use super::connectivity::LayerAudit;
pub(crate) use repair::Repair;
use serde::Serialize;
use std::collections::BTreeMap;

pub(super) const LIMIT: usize = 512;
type Point = [f64; 2];

#[derive(Debug, Clone, Copy, Serialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(tag = "source", rename_all = "snake_case")]
pub(super) enum Source {
    Layers { layer: usize, polygon: usize },
    TopMm { rect: usize },
    BottomMm { rect: usize },
}

#[derive(Debug, Clone, Copy, Serialize, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Wall {
    #[serde(flatten)]
    pub source: Source,
    pub ring: usize,
    pub edge: usize,
}

#[derive(Debug, Serialize)]
struct Slot {
    region: usize,
    #[serde(skip)]
    pitch: f64,
    depth_mm: f64,
    axis: &'static str,
    walls: [Wall; 2],
    first_mm: [Point; 2],
    last_mm: [Point; 2],
    width_range_mm: [f64; 2],
    scanlines: usize,
    reasons: BTreeMap<&'static str, usize>,
    #[serde(skip)]
    last_line: usize,
}

#[derive(Default, Debug, Serialize)]
pub(crate) struct Topology {
    unresolved: Vec<Slot>,
    region_count: usize,
    omitted_scanlines: usize,
    layers: Vec<LayerLocations>,
}

#[derive(Debug, Serialize)]
struct LayerLocations {
    layer: usize,
    depth_mm: f64,
    #[serde(flatten)]
    locations: Locations,
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Locations {
    pub missing: Vec<Missing>,
    pub split: Vec<Split>,
    pub shared: Vec<Contact>,
    pub omitted_polygons: usize,
    pub omitted_pairs: usize,
}

#[derive(Debug, Serialize)]
pub(super) struct Missing {
    pub polygon: usize,
    pub source_bounds_mm: [Point; 2],
}

#[derive(Debug, Serialize)]
pub(super) struct Split {
    pub polygon: usize,
    pub source_bounds_mm: [Point; 2],
    pub component_count: usize,
    pub components: Vec<Extent>,
}

#[derive(Debug, Serialize)]
pub(super) struct Contact {
    pub polygons: [usize; 2],
    #[serde(flatten)]
    pub nodes: Extent,
}

#[derive(Debug, Serialize)]
pub(super) struct Extent {
    first_node_mm: Point,
    bounds_mm: [Point; 2],
    node_count: usize,
}
impl Extent {
    pub fn start(p: Point) -> Self {
        Self {
            first_node_mm: p,
            bounds_mm: [p; 2],
            node_count: 0,
        }
    }
    pub fn record(&mut self, p: Point) {
        for (d, x) in p.into_iter().enumerate() {
            self.bounds_mm[0][d] = self.bounds_mm[0][d].min(x);
            self.bounds_mm[1][d] = self.bounds_mm[1][d].max(x);
        }
        self.node_count += 1;
    }
}

#[derive(Default)]
pub(super) struct Gaps {
    report: Topology,
    by_walls: BTreeMap<(usize, [Wall; 2]), usize>,
}

impl Gaps {
    pub fn record(
        &mut self,
        depth: f64,
        d: usize,
        line: usize,
        walls: [Wall; 2],
        ends: [Point; 2],
        (reason, pitch): (&'static str, f64),
    ) {
        // A slot interrupted by a plug or a resolved cell is two runs.
        // Keep separate parallel slots even when they belong to one polygon.
        let key = (d, walls);
        let width = ends[1][d] - ends[0][d];
        let groups = &mut self.report.unresolved;
        if let Some(&id) = self.by_walls.get(&key) {
            let slot = &mut groups[id];
            if slot.last_line + 1 == line
                && (0..2).all(|i| {
                    let [x, y] = slot.last_mm[i];
                    let [u, v] = ends[i];
                    (x - u).hypot(y - v) <= 1.5 * pitch.max(slot.pitch)
                })
            {
                slot.last_line = line;
                slot.pitch = slot.pitch.max(pitch);
                slot.last_mm = ends;
                slot.scanlines += 1;
                slot.width_range_mm[0] = slot.width_range_mm[0].min(width);
                slot.width_range_mm[1] = slot.width_range_mm[1].max(width);
                *slot.reasons.entry(reason).or_default() += 1;
                return;
            }
        }
        if groups.len() == LIMIT {
            self.report.omitted_scanlines += 1;
            return;
        }
        self.by_walls.insert(key, groups.len());
        groups.push(Slot {
            region: groups.len(),
            pitch,
            depth_mm: depth,
            axis: ["x", "y"][d],
            walls,
            first_mm: ends,
            last_mm: ends,
            width_range_mm: [width; 2],
            scanlines: 1,
            reasons: BTreeMap::from([(reason, 1)]),
            last_line: line,
        });
    }
    pub fn finish(mut self, audits: &mut [LayerAudit], pcb: &super::Pcb) -> Topology {
        self.report.group(pcb);
        for (layer, audit) in audits.iter_mut().enumerate() {
            if audit.counts() != [0; 3] {
                self.report.layers.push(LayerLocations {
                    layer,
                    depth_mm: pcb.layers[layer].depth_mm,
                    locations: std::mem::take(&mut audit.locations),
                });
            }
        }
        self.report
    }
}

// Neighbouring facets of a curved slot often change edge at every scan.
// Only join local evidence where BOTH sides are adjacent in the source.
// Retain each run and its reason counts even after assigning a region ID.
impl Topology {
    fn group(&mut self, pcb: &super::Pcb) {
        let adjacent = |a: Wall, b: Wall| {
            if a.source != b.source || a.ring != b.ring {
                return false;
            }
            let n = match a.source {
                Source::Layers { layer, polygon } => {
                    let poly = &pcb.layers[layer].polygons[polygon];
                    let points = if a.ring == 0 {
                        &poly.outer
                    } else {
                        &poly.holes[a.ring - 1]
                    };
                    points.len() - usize::from(points.first() == points.last())
                }
                _ => 4,
            };
            let d = a.edge.abs_diff(b.edge);
            d <= 1 || d + 1 == n
        };
        let nearby = |a: &Slot, b: &Slot| {
            if a.depth_mm != b.depth_mm || (a.axis == b.axis && a.walls == b.walls) {
                return false;
            }
            let limit = a.pitch.max(b.pitch) * 1.5;
            for flip in [0, 1] {
                if !(0..2).all(|i| adjacent(a.walls[i], b.walls[i ^ flip])) {
                    continue;
                }
                // A perpendicular scan may land in the middle of a long
                // run. Project onto each straight source edge, not just
                // its first and last sampled positions.
                for (samples, run) in [(a, b), (b, a)] {
                    for ends in [samples.first_mm, samples.last_mm] {
                        if (0..2).all(|i| {
                            let [x, y] = ends[i];
                            let [u, v] = run.first_mm[i ^ flip];
                            let [s, t] = run.last_mm[i ^ flip];
                            let (dx, dy) = (s - u, t - v);
                            let norm = dx * dx + dy * dy;
                            let w = if norm > 0. {
                                (((x - u) * dx + (y - v) * dy) / norm).clamp(0., 1.)
                            } else {
                                0.
                            };
                            (x - u - w * dx).hypot(y - v - w * dy) <= limit
                        }) {
                            return true;
                        }
                    }
                }
            }
            false
        };
        let rows = &mut self.unresolved;
        let mut ids: Vec<_> = (0..rows.len()).collect();
        for (i, a) in rows.iter().enumerate() {
            for (j, b) in rows[..i].iter().enumerate() {
                if ids[i] != ids[j] && nearby(a, b) {
                    let old = ids[i].max(ids[j]);
                    let new = ids[i].min(ids[j]);
                    for id in &mut ids[..=i] {
                        if *id == old {
                            *id = new;
                        }
                    }
                }
            }
        }
        let mut regions = BTreeMap::new();
        for (slot, id) in rows.iter_mut().zip(ids) {
            let next = regions.len();
            slot.region = *regions.entry(id).or_insert(next);
        }
        self.region_count = regions.len();
    }
}
