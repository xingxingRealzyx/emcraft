// Nonuniform Cartesian Yee lattice. Lengths are mm, times ns and H is scaled by eta0.
mod adaptive;
mod topology;
pub(crate) use topology::{Repair, Topology};
mod conformal;
pub(super) mod connectivity;
use super::stack::{Kind, edges};
use super::{C, Config, Mesh, Pcb, fabrication};
use std::f64::consts::PI;
pub(super) const ETA: f64 = 376.730313412;

#[derive(Default, Debug, serde::Serialize)]
pub struct Diagnostics {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conformal: Option<conformal::Diagnostics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fabrication: Option<fabrication::Diagnostics>,
    pub refinement_passes: usize,
    pub refined_lines: usize,
    pub xy_pitch_mm: f64,
    pub slot_edges: usize,
    pub compensated_edges: usize,
    pub reopened_gaps: usize,
    pub unresolved_gaps: usize,
    pub edge_pairs: usize,
    pub polygon_count: usize,
    pub collapsed_spans: usize,
    pub via_count: usize,
    pub subcell_vias: usize,
    pub port_edges: usize,
}
type Vec4 = [f32; 4];

pub(super) struct Grid {
    foil: fabrication::Sheet,
    pub loads: super::components::Loads,
    pub(super) axes: [Vec<f64>; 3],
    pub diagnostics: Diagnostics,
    pub topology: Topology,
    pub(super) apertures: Vec<adaptive::Aperture>,
    pub(super) connectivity: Vec<connectivity::LayerAudit>,
    pub ports: Vec<[f32; 2]>,
    pub extra_loss: Vec<Vec4>,
    pub cfg: Config,
    pub coeff: Vec<Vec4>,
    pub axis: Vec<Vec4>,
    pub dt: f64,
    pub min_step: [f64; 3],
    pub pulse_sigma: f64,
    pub steps: usize,
    pub pml: usize,
    pub max_snap: f64,
}

#[derive(Clone, Copy)]
struct Scale {
    xy: f64,
    max_er: f64,
    nz: usize,
    spread: f64,
    pml: usize,
    air: f64,
    max_cell: f64,
}

impl Scale {
    fn new(p: &Pcb) -> Self {
        let shortest = C * 1000. / p.stop_mhz;
        let (xy, nz, spread, pml, air, max_cell) = match p.mesh {
            Mesh::Preview => (0.38_f64, 1, 1.45, 7, 0.24, 0.05),
            Mesh::Standard => (0.235, 2, 1.36, 8, 0.32, 0.04),
            Mesh::Fine => (0.145, 3, 1.31, 9, 0.38, 0.035),
            Mesh::Ultra => (0.115, 4, 1.31, 9, 0.38, 0.035),
        };
        let core_er = p
            .fabrication
            .as_ref()
            .map_or(p.substrate.er, |f| f.max_er(p.substrate.er));
        let max_er = p
            .environment
            .iter()
            .filter(|b| b.kind == Kind::Dielectric)
            .map(|b| b.er)
            .fold(core_er, f64::max);
        Self {
            xy: xy.min(shortest / (12. * max_er.sqrt())),
            max_er,
            nz,
            spread,
            pml,
            air: air * shortest,
            max_cell: max_cell * shortest,
        }
    }
    fn pad(&self, x: &mut Vec<f64>) {
        for side in 0..2 {
            if side == 0 {
                x.reverse();
                for t in x.iter_mut() {
                    *t = -*t;
                }
            }
            let start = *x.last().unwrap();
            let mut h = start - x[x.len() - 2];
            while *x.last().unwrap() - start < self.air || h < self.max_cell {
                h = (h * self.spread).min(self.max_cell);
                x.push(x.last().unwrap() + h);
            }
            for _ in 0..=self.pml {
                x.push(x.last().unwrap() + self.max_cell);
            }
            if side == 0 {
                x.reverse();
                for t in x.iter_mut() {
                    *t = -*t;
                }
            }
        }
    }
    fn axis(&self, p: &Pcb, d: usize, diagnostics: &mut Diagnostics) -> Result<Vec<f64>, String> {
        let s = &p.substrate;
        let mut pins = if d == 2 {
            let mut v = vec![-s.thickness_mm, -s.reference_depth_mm, 0.];
            v.extend(p.layers.iter().map(|l| -l.depth_mm));
            v
        } else {
            let mut v = vec![0., [s.width_mm, s.height_mm][d]];
            let w = if d == 0 { p.port_width_mm / 2. } else { 0. };
            v.extend([p.port_mm[d] - w, p.port_mm[d] + w]);
            v.extend(p.shorts_mm.iter().map(|v| v[d]));
            v
        };
        for b in &p.environment {
            pins.extend([b.bounds_mm[d], b.bounds_mm[d + 3]]);
        }
        pins.sort_by(f64::total_cmp);
        pins.dedup_by(|x, y| (*x - *y).abs() < 1e-8);
        if pins.windows(2).any(|t| t[1] - t[0] < 0.035 - 1e-9) {
            return Err("端口、板边、层、环境或短接柱锚点间距小于 0.035 mm".into());
        }
        let mut h = self.xy;
        if d == 2 {
            h = s.reference_depth_mm / self.nz as f64;
        } else if p.layers.is_empty() {
            // Keep the original rectangular project meshing scheme.
            let mut edges = Vec::new();
            for r in p.top_mm.iter().chain(&p.bottom_mm) {
                edges.extend([r[d], r[d + 2]])
            }
            for v in &p.shorts_mm {
                edges.extend([v[d] - v[2] * 0.5, v[d] + v[2] * 0.5]);
            }
            edges.sort_by(f64::total_cmp);
            for t in edges {
                if pins.iter().all(|x| (x - t).abs() > (h * 0.46).min(0.1085)) {
                    pins.push(t);
                }
            }
            pins.sort_by(f64::total_cmp);
        } else {
            // Prefer long straight boundaries. Put one third of a cell on the
            // metal side when neither line conflicts with physical anchors.
            let mut candidates = vec![];
            let t = 1 - d;
            for layer in p.artwork() {
                for polygon in layer.polygons {
                    for (hole, ring) in polygon.loops().enumerate() {
                        let sign = edges(ring)
                            .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
                            .sum::<f64>()
                            .signum()
                            * if hole == 0 { 1. } else { -1. };
                        for (a, b) in edges(ring) {
                            let len = (b[t] - a[t]).abs();
                            if len >= 3. * h && (a[d] - b[d]).abs() < 1e-8 {
                                let outward =
                                    sign * (b[t] - a[t]).signum() * if d == 0 { 1. } else { -1. };
                                candidates.push((len, a[d], outward));
                            }
                        }
                    }
                }
            }
            candidates.sort_by(|a, b| {
                b.0.total_cmp(&a.0)
                    .then(a.1.total_cmp(&b.1))
                    .then(a.2.total_cmp(&b.2))
            });
            for (_, edge, normal) in candidates {
                let a = edge - normal * h / 3.;
                let b = edge + normal * 2. * h / 3.;
                let i = pins.partition_point(|&x| x < a.min(b));
                if i > 0
                    && i < pins.len()
                    && a.min(b) - pins[i - 1] >= 0.68 * h
                    && pins[i] - a.max(b) >= 0.68 * h
                {
                    pins.splice(i..i, [a.min(b), a.max(b)]);
                    diagnostics.edge_pairs += 1;
                    if pins.len() > 1900 {
                        return Err("网格超出单轴限制".into());
                    }
                }
            }
        }
        let mut x = vec![pins[0]];
        for pair in pins.windows(2) {
            let (mut l, mut r) = (pair[0], pair[1]);
            let mut tail = vec![r];
            let inside_z = d == 2 && l >= -s.thickness_mm && r <= 0.;
            let mut step = if d == 2 && !inside_z { self.xy } else { h };
            let bulk = (self.max_cell / self.max_er.sqrt()).min(1.6);
            if !inside_z
                && (d == 2 || p.layers.is_empty() || r <= 0. || l >= [s.width_mm, s.height_mm][d])
            {
                while r - l > 4. * step && step < bulk {
                    l += step;
                    r -= step;
                    x.push(l);
                    tail.push(r);
                    step = (step * self.spread).min(bulk);
                }
            }
            let n = ((r - l) / step).round().max(1.) as usize;
            if n + x.len() > 1900 {
                return Err("网格超出单轴限制".into());
            }
            for i in 1..n {
                x.push(l + (r - l) * i as f64 / n as f64);
            }
            x.extend(tail.iter().rev());
        }
        if d < 2 && !p.layers.is_empty() {
            adaptive::refine(
                p,
                d,
                h,
                s.reference_depth_mm / self.nz as f64,
                &mut x,
                diagnostics,
            );
            if p.mesh == Mesh::Ultra {
                adaptive::align(p, d, h, &mut x);
            }
        }
        self.pad(&mut x);
        Ok(x)
    }
}

pub(super) fn nearest(axis: &[f64], v: f64) -> usize {
    let j = axis.partition_point(|&x| x < v);
    if j > 0 && (j == axis.len() || v - axis[j - 1] < axis[j] - v) {
        j - 1
    } else {
        j
    }
}

fn cpml(x: &[f64], cdt: f64, n: usize, out: &mut Vec<Vec4>) {
    let last = x.len() - 1;
    for i in 0..=last {
        let right = x[(i + 1).min(last)] - x[i];
        let left = x[i] - x[i.saturating_sub(1)];
        for (offset, h) in [(0.5, right), (0., (left + right) * 0.5)] {
            let depth = (i as f64 + offset).min(last as f64 - i as f64 - offset);
            let r = (1. - depth / n as f64).clamp(0., 1.);
            // Cubic matched electric and magnetic losses, kappa=1, plus
            // complex frequency shift. Derivatives store one recurrence.
            let sigma = 32. * r.powi(3) / (n as f64 * (x[1] - x[0]));
            let alpha = 0.05 * (1. - r) / (x[1] - x[0]);
            let b = (-(sigma + alpha) * cdt).exp();
            let a = sigma / (sigma + alpha) * (b - 1.);
            out.push([(cdt / h.max(1e-9)) as f32, b as f32, a as f32, h as f32]);
        }
    }
}

impl Grid {
    pub(super) fn is_metal(&self, i: usize, d: usize) -> bool {
        // The fourth material lane records finite-conductivity foil directions.
        self.coeff[i][d] == 0. || (self.coeff[i][3] as u8 & (1 << d)) != 0
    }

    pub fn new(p: &Pcb) -> Result<Self, String> {
        Self::refined(p, &[vec![], vec![], vec![]])
    }
    pub(super) fn refined(p: &Pcb, extra: &[Vec<f64>; 3]) -> Result<Self, String> {
        p.validate()?;
        let base = Scale::new(p);
        let empty = &[vec![], vec![], vec![]];
        let mut best = Self::at_scale(p, base, 0, empty)?;
        // A new node shared by distinct copper islands can change the DC
        // circuit. Retry tighter in-plane spacing before allocating any GPU
        // buffers. At most two 5:4 steps keep adjacent preset levels distinct.
        // Rank geometry only, never the frequency response.
        let risk = |g: &Self| {
            g.connectivity.iter().fold([0; 3], |sum, l| {
                let counts = l.counts();
                std::array::from_fn(|i| sum[i] + counts[i])
            })
        };
        for pass in 1..=2 {
            let current = risk(&best);
            if current[0] == 0 && current[1] == 0 {
                break;
            }
            let scale = Scale {
                xy: base.xy * 0.8_f64.powi(pass),
                ..base
            };
            let Ok(next) = Self::at_scale(p, scale, pass as usize, empty) else {
                break;
            };
            let after = risk(&next);
            if after < current && after[1] <= current[1] {
                best = next;
            }
        }
        // The supplied points are relative to the accepted base grid. Freeze
        // its automatic refinement pass before splitting any of its cells.
        if extra.iter().any(|a| !a.is_empty()) {
            let pass = best.diagnostics.refinement_passes;
            let scale = Scale {
                xy: best.diagnostics.xy_pitch_mm,
                ..base
            };
            drop(best);
            best = Self::at_scale(p, scale, pass, extra)?;
        }
        best.loads = super::components::Loads::build(p, &best.axes, best.dt, &mut best.coeff)?;
        best.foil.apply(&mut best.coeff);
        Ok(best)
    }
    fn at_scale(p: &Pcb, scale: Scale, pass: usize, extra: &[Vec<f64>; 3]) -> Result<Self, String> {
        let mut diagnostics = Diagnostics {
            refinement_passes: pass,
            xy_pitch_mm: scale.xy,
            ..Diagnostics::default()
        };
        let build = |d: usize, diagnostics: &mut Diagnostics| -> Result<Vec<f64>, String> {
            let mut x = scale.axis(p, d, diagnostics)?;
            if !extra[d].is_empty() {
                let lo = x[scale.pml + 1];
                let hi = x[x.len() - scale.pml - 2];
                if extra[d]
                    .iter()
                    .any(|u| !u.is_finite() || *u <= lo || *u >= hi)
                {
                    return Err("局部加密线须位于吸收层以内".into());
                }
                let old = x.len();
                // Prefer an existing physical anchor when positions coincide.
                for &a in &extra[d] {
                    if (x[nearest(&x[..old], a)] - a).abs() > 1e-9 {
                        x.push(a);
                    }
                }
                x.sort_by(f64::total_cmp);
                x.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
                diagnostics.refined_lines += x.len() - old;
            }
            Ok(x)
        };
        let (x, y, z) = (
            build(0, &mut diagnostics)?,
            build(1, &mut diagnostics)?,
            build(2, &mut diagnostics)?,
        );
        let (nx, ny, nz) = (x.len(), y.len(), z.len());
        let (node_limit, work_limit) = if p.mesh == Mesh::Ultra
            || (p.mesh == Mesh::Fine && extra.iter().any(|a| !a.is_empty()))
        {
            (14_000_000, 1_600_000_000_000_u64)
        } else {
            (8_000_000, 550_000_000_000_u64)
        };
        if nx + ny + nz > 1900 || nx * ny * nz > node_limit {
            return Err(format!(
                "网格 {nx} × {ny} × {nz} 超出本地计算限制，请降低密度"
            ));
        }
        let min_step = [&x, &y, &z].map(|a| {
            a.windows(2)
                .map(|t| t[1] - t[0])
                .fold(f64::INFINITY, f64::min)
        });
        let cdt = 0.97 / min_step.iter().map(|&d| 1. / (d * d)).sum::<f64>().sqrt();
        let dt = cdt / C;
        let center = (p.stop_mhz + p.start_mhz) / 2000.;
        diagnostics.fabrication = p
            .fabrication
            .as_ref()
            .map(|f| f.diagnostics(center * 1000.));
        let pulse_sigma = 0.32 / ((p.stop_mhz - p.start_mhz) / 1000.).max(center * 0.32);
        let steps = ((10. * pulse_sigma + 24. / center) / dt).ceil() as usize;
        if steps > 180000 || steps as u64 * (nx * ny * nz) as u64 > work_limit {
            return Err("时间步数或总运算量过大，请降低网格密度或检查模型尺寸".into());
        }
        let mut axis = Vec::new();
        for a in [&x, &y, &z] {
            cpml(a, cdt, scale.pml, &mut axis);
        }
        let s = &p.substrate;
        let mut coeff = vec![[1., 1., 1., 0.]; nx * ny * nz];
        let xl = nearest(&x, 0.);
        let xh = nearest(&x, s.width_mm);
        let yl = nearest(&y, 0.);
        let yh = nearest(&y, s.height_mm);
        let zl = nearest(&z, -s.thickness_mm);
        let zh = nearest(&z, 0.);
        let gr = nearest(&z, -s.reference_depth_mm);
        let cond = PI * center * dt * s.er * s.loss_tangent;
        let offset = s.er - 1. + cond;
        let fraction = |q: &[f64], i: usize, l: usize, h: usize| {
            if i == l {
                (q[i + 1] - q[i]) / (q[i + 1] - q[i - 1])
            } else if i == h {
                (q[i] - q[i - 1]) / (q[i + 1] - q[i - 1])
            } else {
                1.
            }
        };
        let mut gaps = topology::Gaps::default();
        let slots = adaptive::Slots::build(p, &x, &y, &z, &mut diagnostics, &mut gaps);
        // The extra slot capacitance scales the electric update without
        // changing the precomputed loss tangent of the host material.
        let profile = fabrication::profile(p, &z, PI * center * dt);
        let finite_copper = p.fabrication.as_ref().is_some_and(|f| f.copper.is_some());
        let conform = p.precision.as_ref().is_some_and(|v| v.conformal);
        let has_dielectric = conform
            || finite_copper
            || profile.is_some()
            || slots.compensated()
            || p.environment.iter().any(|b| b.kind == Kind::Dielectric);
        let mut extra_loss = if has_dielectric {
            vec![[0.; 4]; coeff.len()]
        } else {
            vec![]
        };
        let mut fill = |[xl, yl, zl, xh, yh, zh]: [usize; 6],
                        kind: Kind,
                        er: f64,
                        tan: f64,
                        stack: Option<&[[fabrication::Material; 2]]>| {
            let conductivity = PI * center * dt * er * tan;
            for k in zl..=zh {
                let material = stack.map(|s| s[k]);
                if material.is_some_and(|m| m[0].excess == 0. && m[1].excess == 0.) {
                    continue;
                }
                for j in yl..=yh {
                    for i in xl..=xh {
                        let a = fraction(&x, i, xl, xh);
                        let b = fraction(&y, j, yl, yh);
                        let d = if stack.is_some() {
                            1.
                        } else {
                            fraction(&z, k, zl, zh)
                        };
                        let index = (k * ny + j) * nx + i;
                        let f = [
                            if i < xh { b * d } else { 0. },
                            if j < yh { a * d } else { 0. },
                            if k < zh { a * b } else { 0. },
                        ];
                        for (c, area) in f.into_iter().enumerate() {
                            if area == 0. {
                                continue;
                            }
                            match kind {
                                Kind::Pec => coeff[index][c] = 0.,
                                Kind::Dielectric => {
                                    let m = material.map_or(
                                        fabrication::Material {
                                            excess: er - 1. + conductivity,
                                            loss: conductivity,
                                        },
                                        |m| m[usize::from(c == 2)],
                                    );
                                    coeff[index][c] += (area * m.excess) as f32;
                                    if has_dielectric {
                                        extra_loss[index][c] += (area * m.loss) as f32;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        };
        fill(
            if profile.is_some() {
                [xl, yl, 1, xh, yh, nz - 2]
            } else {
                [xl, yl, zl, xh, yh, zh]
            },
            Kind::Dielectric,
            s.er,
            s.loss_tangent,
            profile.as_deref(),
        );
        // Apply PEC last, including at a shared dielectric/metal boundary.
        for kind in [Kind::Dielectric, Kind::Pec] {
            for body in p.environment.iter().filter(|b| b.kind == kind) {
                let bounds =
                    std::array::from_fn(|d| nearest([&x, &y, &z][d % 3], body.bounds_mm[d]));
                fill(bounds, kind, body.er, body.loss_tangent, None);
            }
        }
        for (index, cell) in coeff.iter_mut().enumerate() {
            for (c, v) in cell.iter_mut().enumerate().take(3) {
                if *v != 0. {
                    *v = 1. / *v;
                }
                if has_dielectric {
                    extra_loss[index][c] = 1. - 2. * extra_loss[index][c] * *v;
                }
            }
        }
        let contour =
            conform.then(|| conformal::Contour::build(p, [&x, &y, &z], &coeff, finite_copper));
        let mut max_snap: f64 = 0.;
        for (rects, k) in [(&p.top_mm, zh), (&p.bottom_mm, gr)] {
            for &[a, b, d, e] in rects {
                let (i0, j0, i1, j1) = (
                    nearest(&x, a),
                    nearest(&y, b),
                    nearest(&x, d),
                    nearest(&y, e),
                );
                if i1 <= i0 || j1 <= j0 {
                    return Err("铜区小于当前网格，请加密网格".into());
                }
                for dist in [x[i0] - a, y[j0] - b, x[i1] - d, y[j1] - e] {
                    max_snap = max_snap.max(dist.abs());
                }
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let v = &mut coeff[(k * ny + j) * nx + i];
                        if i < i1 && !slots.has(k, j * nx + i, 0) {
                            fabrication::mark(&mut v[0], finite_copper);
                        }
                        if j < j1 && !slots.has(k, j * nx + i, 1) {
                            fabrication::mark(&mut v[1], finite_copper);
                        }
                    }
                }
            }
        }
        let mut cuts = Vec::new();
        let mut connectivity = Vec::new();
        for layer in &p.layers {
            let k = nearest(&z, -layer.depth_mm);
            let mut audit = connectivity::Audit::new(&x, &y, &layer.name);
            for (id, polygon) in layer.polygons.iter().enumerate() {
                diagnostics.polygon_count += 1;
                for (d, axis, other) in [(0, &x, &y), (1, &y, &x)] {
                    let (lo, hi) = polygon
                        .outer
                        .iter()
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, r), v| {
                            (l.min(v[1 - d]), r.max(v[1 - d]))
                        });
                    let first = other.partition_point(|&a| a < lo - 1e-8);
                    for (line, &a) in other
                        .iter()
                        .enumerate()
                        .skip(first)
                        .take_while(|&(_, &a)| a <= hi + 1e-8)
                    {
                        polygon.cuts(
                            d,
                            if (a - hi).abs() < 1e-8 {
                                a - 1e-8
                            } else {
                                a + 1e-8
                            },
                            &mut cuts,
                        );
                        let open = |t| {
                            let ij = if d == 0 { line * nx + t } else { t * nx + line };
                            slots.has(k, ij, d)
                        };
                        audit.gaps(id, d, a, axis, &cuts, open);
                        for span in cuts.chunks_exact(2) {
                            let start = nearest(axis, span[0]);
                            let end = nearest(axis, span[1]);
                            if start == end {
                                diagnostics.collapsed_spans += 1;
                            }
                            max_snap = max_snap
                                .max((axis[start] - span[0]).abs())
                                .max((axis[end] - span[1]).abs());
                            for t in start..end {
                                if open(t) {
                                    continue;
                                }
                                let (i, j) = if d == 0 { (t, line) } else { (line, t) };
                                fabrication::mark(
                                    &mut coeff[(k * ny + j) * nx + i][d],
                                    finite_copper,
                                );
                                audit.edge(j * nx + i, d);
                            }
                        }
                    }
                }
                audit.finish_polygon(id, &polygon.outer);
            }
            connectivity.push(audit.finish());
        }
        // A plated barrel is replaced by a solid PEC cylinder. Retain an
        // axial connection even when the entire disk is smaller than one cell.
        for &[a, b, d, from, to] in &p.vias_mm {
            let (low, high) = (nearest(&z, -to), nearest(&z, -from));
            diagnostics.via_count += 1;
            let r = d / 2.;
            let mut found = false;
            for j in nearest(&y, b - r)..=nearest(&y, b + r) {
                for i in nearest(&x, a - r)..=nearest(&x, a + r) {
                    let in_disk = |u: f64, v: f64| (u - a).hypot(v - b) <= r + 1e-9;
                    let on = in_disk(x[i], y[j]);
                    let ex = in_disk((x[i] + x[i + 1]) / 2., y[j]);
                    let ey = in_disk(x[i], (y[j] + y[j + 1]) / 2.);
                    found |= on;
                    for k in low..=high {
                        let v = &mut coeff[(k * ny + j) * nx + i];
                        if ex {
                            v[0] = 0.;
                        }
                        if ey {
                            v[1] = 0.;
                        }
                        if on && k < high {
                            v[2] = 0.;
                        }
                    }
                }
            }
            if !found {
                diagnostics.subcell_vias += 1;
                let (i, j) = (nearest(&x, a), nearest(&y, b));
                for k in low..high {
                    coeff[(k * ny + j) * nx + i][2] = 0.;
                }
            }
        }
        for &[a, b, d] in &p.shorts_mm {
            let (i0, j0, i1, j1) = (
                nearest(&x, a - d / 2.),
                nearest(&y, b - d / 2.),
                nearest(&x, a + d / 2.),
                nearest(&y, b + d / 2.),
            );
            for k in gr..=zh {
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let v = &mut coeff[(k * ny + j) * nx + i];
                        if i < i1 {
                            v[0] = 0.;
                        }
                        if j < j1 {
                            v[1] = 0.;
                        }
                        if k < zh {
                            v[2] = 0.;
                        }
                    }
                }
            }
        }
        let widths =
            contour.map(|c| c.apply(&mut coeff, nx, nx * ny, &slots, &mut diagnostics.conformal));
        let foil = fabrication::Sheet::prepare(
            p,
            [&x, &y, &z],
            cdt,
            &mut coeff,
            &mut extra_loss,
            &mut diagnostics.fabrication,
            widths.as_ref(),
        );
        let apertures = slots.apply(&mut coeff, nx * ny, &mut diagnostics);
        let [px, py] = p.port_mm;
        let w = p.port_width_mm;
        let (left, right) = (px - w / 2., px + w / 2.);
        let (first, last, j) = (nearest(&x, left), nearest(&x, right), nearest(&y, py));
        let mut ports = Vec::new();
        for i in first..=last {
            if (gr..zh).any(|k| coeff[(k * ny + j) * nx + i][2] == 0.) {
                return Err("离散后馈电端口被短路，请检查网格".into());
            }
            let touches = |k: usize| {
                let a = (k * ny + j) * nx + i;
                coeff[a][0] == 0.
                    || coeff[a][1] == 0.
                    || coeff[a - 1][0] == 0.
                    || coeff[a - nx][1] == 0.
            };
            if !touches(gr)
                || !touches(zh)
                || (gr + 1..zh).any(touches)
                || (i < last
                    && [gr, zh]
                        .iter()
                        .any(|&k| coeff[(k * ny + j) * nx + i][0] != 0.))
            {
                return Err("离散后的端口接触不连续或穿过中间导体，请检查网格".into());
            }
            let area = (x[i + 1] - x[i - 1]) * (y[j + 1] - y[j - 1]) / 4.;
            // Each strip carries its dual-cell fraction of the total current.
            let weight = if w == 0. {
                1.
            } else {
                (((x[i + 1] + x[i]) * 0.5).min(right) - ((x[i] + x[i - 1]) * 0.5).max(left)) / w
            };
            ports.push([
                (cdt * ETA * s.reference_depth_mm * weight / (2. * p.z0_ohm * area)) as f32,
                weight as f32,
            ]);
        }
        diagnostics.port_edges = ports.len();
        let channels = if p.precision.as_ref().is_some_and(|v| v.coupled_port) {
            4
        } else {
            ports.len() * (zh - gr)
        };
        if channels * steps > 32_000_000 {
            return Err("端口采样缓冲区过大".into());
        }
        let cfg = Config {
            nx: nx as u32,
            ny: ny as u32,
            nz: nz as u32,
            port_xy: (j * nx + first) as u32,
            low: gr as u32,
            high: zh as u32,
            step: 0,
            min_steps: ((10. * pulse_sigma + 6. / center) / dt).ceil() as u32,
            drive: 0.,
            count: ports.len() as u32,
            extra_loss: has_dielectric as u32,
            loss: if offset > 0. {
                (2. * cond / offset) as f32
            } else {
                0.
            },
            dz: (s.reference_depth_mm / (zh - gr) as f64) as f32,
        };
        Ok(Self {
            axes: [x, y, z],
            foil,
            loads: Default::default(),
            cfg,
            diagnostics,
            topology: gaps.finish(&mut connectivity, p),
            connectivity,
            apertures,
            extra_loss,
            ports,
            coeff,
            axis,
            dt,
            min_step,
            pulse_sigma,
            steps,
            pml: scale.pml,
            max_snap,
        })
    }
}

#[cfg(test)]
mod tests;
