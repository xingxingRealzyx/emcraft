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
    // Archived reports may have only a pass flag. Never accept a positive
    // summary contradicted by an explicit error counter or a malformed count.
    pub(crate) fn passed(geometry: &serde_json::Value, mesh: &serde_json::Value) -> bool {
        geometry["pass"] == true && Self::counts_clear(geometry, mesh)
    }

    pub(super) fn counts_clear(geometry: &serde_json::Value, mesh: &serde_json::Value) -> bool {
        [
            "missing",
            "disconnected",
            "shared_nodes",
            "unresolved_gaps",
            "subcell_vias",
        ]
        .iter()
        .all(|key| geometry.get(key).is_none_or(|v| v.as_u64() == Some(0)))
            && ["unresolved_gaps", "subcell_vias"]
                .iter()
                .all(|key| mesh.get(key).is_none_or(|v| v.as_u64() == Some(0)))
    }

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
        let risk = g.risks();
        Self {
            max_edge_error_mm: worst,
            rms_edge_error_mm: (sum / total.max(1e-30)).sqrt(),
            missing: risk.missing,
            shared_nodes: risk.shared_nodes,
            disconnected: risk.disconnected,
            unresolved_gaps: risk.unresolved_gaps,
            pass: risk.clear(),
        }
    }
}
