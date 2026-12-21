//! Series two-terminal loads on a Yee grid. Changing the assembly must never
//! change the mesh chosen for the underlying copper.
use super::{
    C, Layer, Pcb,
    mesh::{ETA, nearest},
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub name: String,
    pub depth_mm: f64,
    pub a_mm: [f64; 2],
    pub b_mm: [f64; 2],
    pub r_ohm: f64,
    pub l_nh: f64,
    pub c_pf: f64,
}

#[derive(Debug, Serialize)]
pub struct ComponentMesh {
    name: String,
    start_mm: [f64; 2],
    end_mm: [f64; 2],
    depth_mm: f64,
    edges: usize,
    jumper: bool,
}

impl Component {
    fn axis(&self) -> usize {
        usize::from(self.a_mm[0] == self.b_mm[0])
    }

    // Intersect the actual copper before snapping the endpoints. A pad
    // centre may be inside the metal. Only the dielectric gap is loaded.
    fn copper(&self, layers: &[Layer], d: usize, line: f64, a: f64, b: f64) -> Vec<[f64; 2]> {
        let mut cuts = vec![];
        let mut spans = Vec::<[f64; 2]>::new();
        for layer in layers.iter().filter(|l| l.depth_mm == self.depth_mm) {
            for poly in &layer.polygons {
                poly.cuts(d, line, &mut cuts);
                for span in cuts.chunks_exact(2) {
                    if span[0] <= b && span[1] >= a && span[0] < span[1] {
                        spans.push([span[0], span[1]]);
                    }
                }
            }
        }
        spans.sort_unstable_by(|u, v| u[0].total_cmp(&v[0]));
        let mut copper = Vec::<[f64; 2]>::new();
        for s in spans {
            match copper.last_mut() {
                Some(old) if s[0] <= old[1] + 1e-9 => old[1] = old[1].max(s[1]),
                _ => copper.push(s),
            }
        }
        copper
    }

    fn gap(&self, layers: &[Layer], line: f64) -> Result<[f64; 2], String> {
        let d = self.axis();
        let a = self.a_mm[d].min(self.b_mm[d]);
        let b = self.a_mm[d].max(self.b_mm[d]);
        let copper = self.copper(layers, d, line, a, b);
        if copper.len() != 2 || copper[0][0] > a || copper[1][1] < b {
            return Err(format!(
                "{} 的两端须位于同层焊盘上且只跨一个铜间隙",
                self.name
            ));
        }
        Ok([copper[0][1], copper[1][0]])
    }
}

impl Pcb {
    pub(super) fn check_components(&self) -> Result<(), String> {
        if self.components.is_empty() {
            return Ok(());
        }
        if self.components.len() > 128 {
            return Err("最多支持 128 个贴片元件".into());
        }
        let mut names = HashSet::new();
        let layers = self.artwork();
        for c in &self.components {
            if c.name.trim().is_empty()
                || c.name.chars().count() > 64
                || c.name.chars().any(char::is_control)
                || !names.insert(c.name.trim())
            {
                return Err("贴片名称不能为空、重复、包含控制字符或超过 64 字符".into());
            }
            if !(0.0..=1e9).contains(&c.r_ohm)
                || !(0.0..=1e6).contains(&c.l_nh)
                || !(0.0..=1e9).contains(&c.c_pf)
                || c.a_mm == c.b_mm
                || c.a_mm[1 - c.axis()] != c.b_mm[1 - c.axis()]
                || [c.a_mm, c.b_mm].iter().any(|v| {
                    !(0.0..=self.substrate.width_mm).contains(&v[0])
                        || !(0.0..=self.substrate.height_mm).contains(&v[1])
                })
            {
                return Err(format!("{} 参数超限或不是板内水平/垂直贴片", c.name));
            }
            let d = c.axis();
            let line = c.a_mm[1 - d];
            let [lo, hi] = c.gap(&layers, line)?;
            let w = self.port_width_mm * 0.5;
            let [x, y] = self.port_mm;
            if c.depth_mm > 0.
                && c.depth_mm < self.substrate.reference_depth_mm
                && (if d == 0 {
                    line == y && x + w >= lo && x - w <= hi
                } else {
                    (x - line).abs() <= w && y >= lo && y <= hi
                })
            {
                return Err(format!("{} 穿过馈电端口", c.name));
            }
        }
        Ok(())
    }
}

// Mirrors Branch in fields.metal. The 16-byte groups keep the same
// offsets in Metal, C and Rust. One current is shared by ALL series edges.
#[repr(C)]
pub(super) struct Branch {
    pub(super) path: [u32; 4], // first node, stride, direction, number of edges
    drive: [f32; 4],           // 2L/dt, dt/(2C), inverse diagonal, total coupling
    pub(super) offset: [u32; 4],
}
const _: () = assert!(size_of::<Branch>() == 48);

#[derive(Default)]
pub(super) struct Loads {
    pub mesh: Vec<ComponentMesh>,
    pub branches: Vec<Branch>,
    pub edges: Vec<[f32; 2]>,
}

impl Loads {
    pub fn build(
        p: &Pcb,
        axes: &[Vec<f64>; 3],
        dt: f64,
        coeff: &mut [[f32; 4]],
    ) -> Result<Self, String> {
        let mut out = Self::default();
        if p.components.is_empty() {
            return Ok(out);
        }
        let layers = p.artwork();
        let [x, y, z] = axes;
        let plane = x.len() * y.len();
        let mut occupied = HashSet::new();
        let mut shorts = vec![];
        for c in &p.components {
            let d = c.axis();
            let (axis, other) = (&axes[d], &axes[1 - d]);
            let station = nearest(other, c.a_mm[1 - d]);
            let k = nearest(z, -c.depth_mm);
            let stride = [1, x.len()][d];
            let index = |i: usize| k * plane + station * [x.len(), 1][d] + i * stride;
            let pos = |i: usize| {
                if d == 0 {
                    [axis[i], other[station]]
                } else {
                    [other[station], axis[i]]
                }
            };
            let mut a = nearest(axis, c.a_mm[d].min(c.b_mm[d]));
            let mut b = nearest(axis, c.a_mm[d].max(c.b_mm[d]));
            let metal = |i: usize| coeff[index(i)][d] == 0.;
            while a < b && metal(a) {
                a += 1;
            }
            while a < b && metal(b - 1) {
                b -= 1;
            }
            let touches = |i: usize| {
                let u = index(i);
                (coeff[u][0] == 0.
                    || coeff[u][1] == 0.
                    || coeff[u - 1][0] == 0.
                    || coeff[u - x.len()][1] == 0.)
                    || coeff[u][2] == 0.
                    || coeff[u - plane][2] == 0.
            };
            // Moving to a nearby grid line must not silently switch to an
            // adjacent pad. Each pin must stay on copper for the entire move.
            let line = other[station];
            let [lo, hi] = c.gap(&layers, line)?;
            if line != c.a_mm[1 - d] {
                for pin in [c.a_mm, c.b_mm] {
                    let low = pin[1 - d].min(line);
                    let high = pin[1 - d].max(line);
                    if !c
                        .copper(&layers, 1 - d, pin[d], low, high)
                        .iter()
                        .any(|v| v[0] <= low && v[1] >= high)
                    {
                        return Err(format!("{} 离散后脱离原焊盘，请加密网格", c.name));
                    }
                }
            }
            let px = nearest(x, p.port_mm[0] - p.port_width_mm / 2.)
                ..=nearest(x, p.port_mm[0] + p.port_width_mm / 2.);
            let py = nearest(y, p.port_mm[1]);
            if k > nearest(z, -p.substrate.reference_depth_mm)
                && k < nearest(z, 0.)
                && (a..=b).any(|i| {
                    let u = index(i) % plane;
                    u / x.len() == py && px.contains(&(u % x.len()))
                })
            {
                return Err(format!("{} 离散后穿过馈电端口", c.name));
            }
            if a >= b
                || !touches(a)
                || !touches(b)
                || (a + 1..b).any(touches)
                || axis[a] >= hi
                || axis[b] <= lo
                || (a..b).any(metal)
            {
                return Err(format!(
                    "{} 在此网格无法连接两个独立焊盘或跨过第三导体，请加密网格或调整端点",
                    c.name
                ));
            }
            // No two GPU threads may write even distinct lanes of one float4.
            for i in a..b {
                if !occupied.insert(index(i)) {
                    return Err(format!("{} 与已有贴片在网格上重叠", c.name));
                }
            }
            let jumper = c.r_ohm == 0. && c.l_nh == 0. && c.c_pf == 0.;
            out.mesh.push(ComponentMesh {
                name: c.name.clone(),
                start_mm: pos(a),
                end_mm: pos(b),
                depth_mm: -z[k],
                edges: b - a,
                jumper,
            });
            if jumper {
                shorts.extend((a..b).map(|i| (index(i), d)));
                continue;
            }
            let offset = out.edges.len();
            let area = (other[station + 1] - other[station - 1]) * (z[k + 1] - z[k - 1]) * 0.25;
            let mut coupling = 0.;
            for i in a..b {
                let length = axis[i + 1] - axis[i];
                let gain = dt * C * ETA * f64::from(coeff[index(i)][d]) / area;
                out.edges.push([length as f32, gain as f32]);
                coupling += length * gain;
            }
            let l = 2. * c.l_nh / dt;
            let cap = if c.c_pf == 0. { 0. } else { 500. * dt / c.c_pf };
            let inv = 1. / (c.r_ohm + l + cap + 0.5 * coupling);
            let drive = [l, cap, inv, coupling].map(|v| v as f32);
            if !drive.iter().all(|v| v.is_finite()) || !drive[2].is_normal() {
                return Err(format!("{} 参数超出时域计算精度", c.name));
            }
            out.branches.push(Branch {
                path: [index(a) as u32, stride as u32, d as u32, (b - a) as u32],
                drive,
                offset: [offset as u32, 0, 0, 0],
            });
        }
        for (i, d) in shorts {
            coeff[i][d] = 0.;
        }
        Ok(out)
    }
}
