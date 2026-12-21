//! Geometric error before materials or any excitation are evaluated.
use super::{
    Pcb,
    mesh::{Grid, nearest},
    stack::edges,
};

#[derive(Debug, serde::Serialize)]
pub struct Geometry {
    pub max_edge_error_mm: f64,
    pub rms_edge_error_mm: f64,
    pub missing: usize,
    pub disconnected: usize,
    pub shared_nodes: usize,
    pub unresolved_gaps: usize,
    pub pass: bool,
}
impl Geometry {
    pub(super) fn audit(p: &Pcb, g: &Grid) -> Self {
        let mut total = 0.;
        let mut sum = 0.;
        let mut worst = 0f64;
        for l in p.artwork() {
            for poly in &l.polygons {
                for ring in poly.loops() {
                    for (a, b) in edges(ring) {
                        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                        let len = dx.hypot(dy);
                        if len <= 1e-12 {
                            continue;
                        }
                        // Sample the projected offset on the dominant set of
                        // Yee scanlines. Include short segments with no cuts.
                        let t = usize::from(dy.abs() > dx.abs());
                        let d = 1 - t;
                        let line = &g.axes[t];
                        let normal = &g.axes[d];
                        let start = line.partition_point(|v| *v < a[t].min(b[t]));
                        let end = line.partition_point(|v| *v < a[t].max(b[t]));
                        let n = (end - start).max(1);
                        let mut measure = |s: f64| {
                            let u = a[d] + (s - a[t]) * (b[d] - a[d]) / (b[t] - a[t]);
                            let err =
                                (normal[nearest(normal, u)] - u).abs() * (b[t] - a[t]).abs() / len;
                            sum += err * err * len / n as f64;
                            worst = worst.max(err);
                        };
                        if end == start {
                            measure((a[t] + b[t]) * 0.5);
                        }
                        for &s in &line[start..end] {
                            measure(s);
                        }
                        total += len;
                    }
                }
            }
        }
        let mut counts = [0; 3];
        for layer in &g.connectivity {
            for (n, add) in counts.iter_mut().zip(layer.counts()) {
                *n += add;
            }
        }
        let [missing, shared_nodes, disconnected] = counts;
        let unresolved_gaps = g.diagnostics.unresolved_gaps;
        Self {
            max_edge_error_mm: worst,
            rms_edge_error_mm: (sum / total.max(1e-30)).sqrt(),
            missing,
            shared_nodes,
            disconnected,
            unresolved_gaps,
            pass: counts == [0; 3] && unresolved_gaps == 0 && g.diagnostics.subcell_vias == 0,
        }
    }
}
