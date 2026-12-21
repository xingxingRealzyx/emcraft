//! Physical artwork in board coordinates. Depth is positive into the board.
//! Layer islands are filled independently with an even/odd hole rule.
use super::Pcb;
use serde::{Deserialize, Serialize};
pub(super) type XY = [f64; 2];
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub name: String,
    pub depth_mm: f64,
    pub polygons: Vec<Polygon>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Polygon {
    pub outer: Vec<XY>,
    #[serde(default)]
    pub holes: Vec<Vec<XY>>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Pec,
    Dielectric,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub name: String,
    pub kind: Kind,
    pub bounds_mm: [f64; 6],
    pub er: f64,
    pub loss_tangent: f64,
}
pub(super) fn edges(v: &[XY]) -> impl Iterator<Item = (XY, XY)> + '_ {
    v.iter().copied().zip(v.iter().copied().cycle().skip(1))
}
fn contains(ring: &[XY], point: XY) -> bool {
    edges(ring)
        .filter(|(a, b)| {
            (a[1] > point[1]) != (b[1] > point[1])
                && a[0] + (point[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) > point[0]
        })
        .count()
        % 2
        == 1
}

fn cross(a: XY, b: XY, c: XY) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

#[derive(Clone, Copy)]
struct Edge {
    ring: usize,
    index: usize,
    count: usize,
    a: XY,
    b: XY,
}
impl Edge {
    fn lo(self, d: usize) -> f64 {
        self.a[d].min(self.b[d])
    }
    fn hi(self, d: usize) -> f64 {
        self.a[d].max(self.b[d])
    }
    fn intersects(self, s: Self) -> bool {
        if s.hi(1) < self.lo(1) || self.hi(1) < s.lo(1) {
            return false;
        }
        let gap = self.index.abs_diff(s.index);
        if self.ring == s.ring && (gap == 1 || gap + 1 == self.count) {
            return false;
        }
        cross(self.a, self.b, s.a) * cross(self.a, self.b, s.b) <= 0.
            && cross(s.a, s.b, self.a) * cross(s.a, s.b, self.b) <= 0.
    }
}
impl Polygon {
    // Require simple rings. A hole outside the outline would become an
    // isolated conductor under even/odd filling. Check crossings with a
    // sweep over X rather than testing every pair of edges on large boards.
    fn check_rings(&self, budget: &mut usize) -> Result<(), String> {
        let mut lines = vec![];
        let limit = || "轮廓相交检查过于复杂，请先简化多边形".to_owned();
        for (ring, path) in self.loops().enumerate() {
            let mut v = path.as_slice();
            if v.first() == v.last() {
                v = &v[..v.len() - 1];
            }
            for (index, (a, b)) in edges(v).enumerate() {
                let c = v[(index + 2) % v.len()];
                let overlap = cross(a, b, c) == 0.
                    && (a[0] - b[0]) * (c[0] - b[0]) + (a[1] - b[1]) * (c[1] - b[1]) > 0.;
                if a == b || overlap {
                    return Err("轮廓存在重复点或折返边".into());
                }
                lines.push(Edge {
                    ring,
                    index,
                    count: v.len(),
                    a,
                    b,
                });
            }
        }
        lines.sort_unstable_by(|a, b| a.lo(0).total_cmp(&b.lo(0)));
        let mut active = Vec::<Edge>::new();
        for edge in lines {
            *budget = budget.checked_sub(active.len()).ok_or_else(limit)?;
            active.retain(|e| e.hi(0) >= edge.lo(0));
            if active.iter().any(|e| e.intersects(edge)) {
                return Err("多边形轮廓自交或开窗边界相交".into());
            }
            active.push(edge);
        }
        for (id, hole) in self.holes.iter().enumerate() {
            *budget = budget
                .checked_sub(self.outer.len() + self.holes.iter().map(Vec::len).sum::<usize>())
                .ok_or_else(limit)?;
            if !contains(&self.outer, hole[0])
                || self
                    .holes
                    .iter()
                    .enumerate()
                    .any(|(j, other)| id != j && contains(other, hole[0]))
            {
                return Err("开窗必须在铜区内部且不可嵌套，铜岛请单独建模".into());
            }
        }
        Ok(())
    }

    pub(super) fn loops(&self) -> impl Iterator<Item = &Vec<XY>> {
        std::iter::once(&self.outer).chain(self.holes.iter())
    }
    // Intersect a scanline along axis d with the filled contour. Half-open
    // edge inclusion counts shared vertices only once, independent of winding.
    pub(super) fn cuts(&self, d: usize, line: f64, coords: &mut Vec<f64>) {
        coords.clear();
        let s = 1 - d;
        for v in self.loops() {
            for (a, b) in edges(v) {
                if (a[s] <= line) != (b[s] <= line) {
                    coords.push(a[d] + (line - a[s]) * (b[d] - a[d]) / (b[s] - a[s]));
                }
            }
        }
        coords.sort_unstable_by(f64::total_cmp);
    }
}
impl Pcb {
    pub(super) fn artwork(&self) -> Vec<Layer> {
        let mut out = self.layers.clone();
        for (name, depth_mm, rects) in [
            ("top", 0., &self.top_mm),
            (
                "reference",
                self.substrate.reference_depth_mm,
                &self.bottom_mm,
            ),
        ] {
            if rects.is_empty() {
                continue;
            }
            let polygons = rects
                .iter()
                .map(|&[a, b, c, d]| Polygon {
                    outer: vec![[a, b], [c, b], [c, d], [a, d]],
                    holes: vec![],
                })
                .collect();
            out.push(Layer {
                name: name.to_owned(),
                depth_mm,
                polygons,
            });
        }
        out
    }
    pub(super) fn check_stack(&self) -> Result<(), String> {
        let s = &self.substrate;
        if self.layers.len() > 32 || self.vias_mm.len() > 4096 || self.environment.len() > 16 {
            return Err("超出 32 层、4096 个过孔或 16 个环境体的模型限制".into());
        }
        let mut n = 0;
        let mut budget = 25_000_000;
        for (index, l) in self.layers.iter().enumerate() {
            if !(0.0..=s.thickness_mm).contains(&l.depth_mm)
                || l.name.trim().is_empty()
                || self.layers[..index]
                    .iter()
                    .any(|k| (k.depth_mm - l.depth_mm).abs() < 0.035 || k.name == l.name)
            {
                return Err("铜层须使用独立名称，层深在板内，层间距至少 0.035 mm".into());
            }
            for poly in &l.polygons {
                for v in poly.loops() {
                    n += v.len();
                    if v.len() < 3
                        || n > 100_000
                        || v.iter().any(|&[x, y]| {
                            !(0.0..=s.width_mm).contains(&x) || !(0.0..=s.height_mm).contains(&y)
                        })
                        || edges(v)
                            .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
                            .sum::<f64>()
                            .abs()
                            < 1e-11
                    {
                        return Err(format!("{} 存在退化、越界或过多的轮廓顶点", l.name));
                    }
                }
                poly.check_rings(&mut budget)?;
            }
        }
        let planes = self.artwork();
        let [px, py] = self.port_mm;
        let w = self.port_width_mm;
        if w != 0. && !(0.1..=10.).contains(&w) {
            return Err("端口宽度为 0 或 0.1 至 10 mm".into());
        }
        if !(0.0..=s.width_mm).contains(&px) || !(0.0..=s.height_mm).contains(&py) {
            return Err("馈点越出板框".into());
        }
        let mut cuts = vec![];
        let intervals = |l: &Layer, y: f64, buf: &mut Vec<f64>| {
            let mut spans = vec![];
            for p in &l.polygons {
                p.cuts(0, y, buf);
                spans.extend(buf.chunks_exact(2).map(|v| (v[0], v[1])));
            }
            spans
        };
        for depth in [0., s.reference_depth_mm] {
            let mut spans: Vec<_> = planes
                .iter()
                .filter(|l| l.depth_mm == depth)
                .flat_map(|l| intervals(l, py, &mut cuts))
                .collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut end = px - w / 2.;
            let mut covered = false;
            for (l, r) in spans {
                if l <= end + 1e-8 && r >= end {
                    end = r;
                    covered = true;
                }
            }
            if !covered || end + 1e-8 < px + w / 2. {
                return Err("端口的整个横截面必须同时接触顶面和参考面的连续铜区".into());
            }
        }
        for l in &planes {
            if l.depth_mm > 0.
                && l.depth_mm < s.reference_depth_mm
                && intervals(l, py, &mut cuts)
                    .iter()
                    .any(|&(a, b)| a <= px + w / 2. && b >= px - w / 2.)
            {
                return Err("端口穿过中间导体，需调整参考层或馈点".into());
            }
        }
        for &[x, y, d] in &self.shorts_mm {
            if !(0.04..=10.).contains(&d)
                || !(d / 2.0..=s.width_mm - d / 2.).contains(&x)
                || !(d / 2.0..=s.height_mm - d / 2.).contains(&y)
                || ((px - x).abs() <= d / 2. + w / 2. && (py - y).abs() <= d / 2.)
                || [0., s.reference_depth_mm].iter().any(|&z| {
                    !planes.iter().any(|l| {
                        l.depth_mm == z
                            && intervals(l, y, &mut cuts)
                                .iter()
                                .any(|&(a, b)| a <= x && x <= b)
                    })
                })
            {
                return Err("短接柱须连接两层铜区且不能遮挡端口".into());
            }
        }
        for &[x, y, d, a, b] in &self.vias_mm {
            if !(0.035..=15.).contains(&d)
                || !(d / 2.0..=s.width_mm - d / 2.).contains(&x)
                || !(d / 2.0..=s.height_mm - d / 2.).contains(&y)
                || !(0.0..b).contains(&a)
                || !(a + 0.035..=s.thickness_mm).contains(&b)
                || [a, b]
                    .iter()
                    .any(|&z| !planes.iter().any(|l| l.depth_mm == z))
                || (a <= s.reference_depth_mm
                    && ((px - x).abs() - w / 2.).max(0.).hypot(py - y) <= d / 2.)
            {
                return Err("过孔尺寸、起止层或位置无效，检查是否遮挡端口".into());
            }
        }
        for (i, body) in self.environment.iter().enumerate() {
            let r = body.bounds_mm;
            if body.name.trim().is_empty()
                || r.iter().any(|a| !(-300.0..=600.).contains(a))
                || (0..3).any(|a| r[a + 3] - r[a] < 0.15 - 1e-9)
                || (r[2] < 0.
                    && r[5] > -s.thickness_mm
                    && r[0] < s.width_mm
                    && r[1] < s.height_mm
                    && r[3] > 0.
                    && r[4] > 0.)
                || !(1.0..=25.).contains(&body.er)
                || !(0.0..=0.25).contains(&body.loss_tangent)
            {
                return Err("环境体不可与基板重叠，各边至少 0.15 mm，材料参数有效".into());
            }
            for other in &self.environment[..i] {
                let q = other.bounds_mm;
                if (0..3).all(|a| r[a] < q[a + 3] && q[a] < r[a + 3]) {
                    return Err("环境体不可互相重叠".into());
                }
            }
        }
        Ok(())
    }
}
