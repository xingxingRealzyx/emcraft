//! Inspect each polygon after rasterization, before the union with other
//! polygons, rectangular overlays or via barrels. Only a planar graph of
//! electric edges is considered here. This is not a board-level netlist.
use super::topology::{Contact, Extent, LIMIT, Locations, Missing, Split};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
struct Gap {
    polygon: usize,
    from_mm: [f64; 2],
    to_mm: [f64; 2],
}

#[derive(Debug, Serialize)]
pub(crate) struct LayerAudit {
    name: String,
    #[serde(skip)]
    pub(super) locations: Locations,
    missing: Vec<usize>,
    split: Vec<usize>,
    shared_nodes: BTreeSet<[usize; 2]>,
    closed_gap_count: usize,
    closed_gaps: Vec<Gap>,
}

impl LayerAudit {
    pub(crate) fn counts(&self) -> [usize; 3] {
        [
            self.missing.len(),
            self.shared_nodes.len(),
            self.split.len(),
        ]
    }
}

pub(super) struct Audit<'a> {
    x: &'a [f64],
    y: &'a [f64],
    pairs: BTreeMap<[usize; 2], Extent>,
    remaining: usize,
    nx: usize,
    // Two bits per axis for the two directions, plus a mark for traversal.
    links: Vec<u8>,
    owner: Vec<usize>,
    touched: Vec<usize>,
    todo: Vec<usize>,
    layer: LayerAudit,
}

impl<'a> Audit<'a> {
    fn point(&self, v: usize) -> [f64; 2] {
        [self.x[v % self.nx], self.y[v / self.nx]]
    }
    pub fn new(x: &'a [f64], y: &'a [f64], name: &str) -> Self {
        let (nx, ny) = (x.len(), y.len());
        Self {
            nx,
            x,
            y,
            pairs: BTreeMap::new(),
            remaining: LIMIT,
            links: vec![0; nx * ny],
            owner: vec![usize::MAX; nx * ny],
            touched: vec![],
            todo: vec![],
            layer: LayerAudit {
                name: name.to_owned(),
                locations: Locations::default(),
                missing: vec![],
                split: vec![],
                shared_nodes: BTreeSet::new(),
                closed_gap_count: 0,
                closed_gaps: vec![],
            },
        }
    }
    // Two retained metal spans separated in the artwork can end at the
    // same grid vertex. Keep the original coordinates for review. Multiple
    // scanlines can touch a single slot or the boundary of a drilled hole.
    pub fn gaps(
        &mut self,
        polygon: usize,
        d: usize,
        station: f64,
        axis: &[f64],
        cuts: &[f64],
        open: impl Fn(usize) -> bool,
    ) {
        use super::nearest;
        let point = |v| if d == 0 { [v, station] } else { [station, v] };
        for q in cuts.windows(4).step_by(2) {
            let end = nearest(axis, q[1]);
            if q[2] - q[1] > 1e-7
                && end == nearest(axis, q[2])
                && nearest(axis, q[0]) < end
                && end < nearest(axis, q[3])
                && !open(super::adaptive::cell(axis, (q[1] + q[2]) / 2.))
            {
                self.layer.closed_gap_count += 1;
                if self.layer.closed_gaps.len() < 512 {
                    self.layer.closed_gaps.push(Gap {
                        polygon,
                        from_mm: point(q[1]),
                        to_mm: point(q[2]),
                    });
                }
            }
        }
    }

    pub fn edge(&mut self, i: usize, d: usize) {
        let j = i + if d == 0 { 1 } else { self.nx };
        if self.links[i] == 0 {
            self.touched.push(i);
        }
        if self.links[j] == 0 {
            self.touched.push(j);
        }
        self.links[i] |= 1 << (2 * d);
        self.links[j] |= 2 << (2 * d);
    }
    pub fn finish_polygon(&mut self, polygon: usize, outer: &[[f64; 2]]) {
        let mut fragments = Vec::new();
        let mut components = 0;
        for &start in &self.touched {
            if self.owner[start] != usize::MAX {
                let pair = [self.owner[start], polygon];
                let fresh = self.layer.shared_nodes.insert(pair);
                let point = self.point(start);
                if fresh && self.pairs.len() < LIMIT {
                    self.pairs.insert(pair, Extent::start(point));
                }
                if let Some(extent) = self.pairs.get_mut(&pair) {
                    extent.record(point);
                }
            } else {
                self.owner[start] = polygon;
            }
            if self.links[start] & 16 != 0 {
                continue;
            }
            components += 1;
            let mut extent = Extent::start(self.point(start));
            self.todo.push(start);
            while let Some(v) = self.todo.pop() {
                let flags = self.links[v];
                if flags & 16 != 0 {
                    continue;
                }
                self.links[v] |= 16;
                extent.record(self.point(v));
                if flags & 1 != 0 {
                    self.todo.push(v + 1)
                }
                if flags & 2 != 0 {
                    self.todo.push(v - 1)
                }
                if flags & 4 != 0 {
                    self.todo.push(v + self.nx)
                }
                if flags & 8 != 0 {
                    self.todo.push(v - self.nx)
                }
            }
            if fragments.len() < self.remaining {
                fragments.push(extent);
            }
        }
        for v in self.touched.drain(..) {
            self.links[v] = 0;
        }
        match components {
            0 => self.layer.missing.push(polygon),
            1 => return,
            _ => self.layer.split.push(polygon),
        }
        let locations = &mut self.layer.locations;
        if self.remaining == 0 {
            locations.omitted_polygons += 1;
            return;
        }
        let mut source_bounds_mm = [outer[0]; 2];
        for point in outer {
            for (d, &x) in point.iter().enumerate() {
                source_bounds_mm[0][d] = source_bounds_mm[0][d].min(x);
                source_bounds_mm[1][d] = source_bounds_mm[1][d].max(x);
            }
        }
        self.remaining -= fragments.len().max(1);
        if components == 0 {
            locations.missing.push(Missing {
                polygon,
                source_bounds_mm,
            });
        } else {
            locations.split.push(Split {
                polygon,
                source_bounds_mm,
                component_count: components,
                components: fragments,
            });
        }
    }
    pub fn finish(mut self) -> LayerAudit {
        self.layer.locations.omitted_pairs = self.layer.shared_nodes.len() - self.pairs.len();
        self.layer.locations.shared = self
            .pairs
            .into_iter()
            .map(|(polygons, nodes)| Contact { polygons, nodes })
            .collect();
        self.layer
    }
}
