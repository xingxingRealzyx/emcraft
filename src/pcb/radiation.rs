//! Frequency-domain Huygens surface and local field monitors on a nonuniform
//! Yee grid. All fields use peak phasors for 1 W incident at the board port.
use super::{
    C, Complex as Z, Geometry, Pcb, Point,
    mesh::{ETA, Grid, nearest},
};
use serde::Serialize;
use std::f64::consts::{PI, TAU};
type Index = [usize; 3];
type Vector = [Z; 3];
type Dft = [[f32; 4]; 4];

#[derive(Debug, Serialize)]
pub struct Fields {
    pub mhz: f64,
    pub theta_deg: Vec<f64>,
    pub phi_deg: Vec<f64>,
    pub directivity_dbi: Vec<f64>,
    pub gain_dbi: Vec<f64>,
    pub realized_gain_dbi: Vec<f64>,
    pub peak_directivity_dbi: f64,
    pub peak_gain_dbi: f64,
    pub peak_realized_gain_dbi: f64,
    pub efficiency_pct: f64,
    pub accepted_w: f64,
    pub radiated_w: f64,
    pub flux_w: f64,
    pub power_error_pct: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub balance: Option<Balance>,
    #[serde(skip)]
    pub(super) candidates: [Vec<f64>; 3],
    pub reliable: bool,
    pub warnings: Vec<String>,
    pub planes: Vec<FieldPlane>,
    #[serde(skip)]
    radiation: Radiation,
    pub box_mm: [[f64; 3]; 2],
    pub sample_interval: u32,
}
/// Data payload of the public component library's radiation model. A local
/// export carries no library identity, measured status or review claim.
#[derive(Debug, Serialize)]
pub struct Radiation {
    kind: &'static str,
    phase_center_mm: [f64; 3],
    fields: Vec<PolarizedField>,
}

#[derive(Debug, Serialize)]
struct PolarizedField {
    hz: f64,
    azimuth_deg: f64,
    elevation_deg: f64,
    e_theta_v_m: [f64; 2],
    e_phi_v_m: [f64; 2],
}

impl super::Report {
    /// Keep the ordinary fields report small. Only explicitly export a
    /// pattern after the same checks used by the field solver.
    pub fn radiation(&self) -> Result<&Radiation, String> {
        let f = self.fields.as_ref().ok_or("缺少目标频点远场")?;
        if !self.converged || !f.reliable || !f.warnings.is_empty() {
            return Err(format!(
                "远场未通过质量检查，未导出复场 · {}",
                f.warnings.join(" · ")
            ));
        }
        if let Some(rf) = &self.rf
            && (!(0.0..=0.001).contains(&rf.max_source_residual)
                || !(0.0..=0.001).contains(&rf.max_independent_s11_delta))
        {
            return Err("板端入射波或独立 S11 探针误差超过 0.001，未导出复场".into());
        }
        Ok(&f.radiation)
    }
}

#[derive(Debug, Serialize)]
pub struct FieldPlane {
    pub name: String,
    pub depth_mm: f64,
    pub x_mm: Vec<f64>,
    pub y_mm: Vec<f64>,
    pub e_v_m: Vec<f32>,
    pub h_a_m: Vec<f32>,
    pub j_a_m: Vec<f32>,
}
#[derive(Default)]
pub(super) struct Probes {
    pub indices: Vec<u32>,
    pub values: Vec<Dft>,
    pub phasors: Vec<[f32; 4]>,
    pub interval: u32,
    offset: Vec<u32>,
    stride: Index,
    lo: Index,
    hi: Index,
    rows: Vec<(String, usize)>,
    xs: Vec<usize>,
    ys: Vec<usize>,
}
fn at(q: Index, s: Index) -> usize {
    q[0] + q[1] * s[1] + q[2] * s[2]
}
fn faces(lo: Index, hi: Index, mut f: impl FnMut(Index, usize, usize, usize, f64)) {
    for d in 0..3 {
        let (u, v) = ((d + 1) % 3, (d + 2) % 3);
        for (level, sign) in [(lo[d], -1.), (hi[d], 1.)] {
            let mut q = lo;
            q[d] = level;
            for b in lo[v]..hi[v] {
                q[v] = b;
                for a in lo[u]..hi[u] {
                    q[u] = a;
                    f(q, d, u, v, sign);
                }
            }
        }
    }
}
fn mag(v: Vector) -> f64 {
    v.iter().map(Z::norm_sqr).sum::<f64>().sqrt()
}

impl Probes {
    pub(super) fn prepare(p: &Pcb, g: &Grid) -> Result<Self, String> {
        let [x, y, z] = &g.axes;
        let s = &p.substrate;
        let mut bottom = [0., 0., -s.thickness_mm];
        let mut top = [s.width_mm, s.height_mm, 0.];
        for body in &p.environment {
            for d in 0..3 {
                bottom[d] = bottom[d].min(body.bounds_mm[d]);
                top[d] = top[d].max(body.bounds_mm[d + 3]);
            }
        }
        let dims = [x.len(), y.len(), z.len()];
        let stride = [1, x.len(), x.len() * y.len()];
        // All six faces must lie in free space, inside the CPML, with one
        // additional magnetic interpolation layer clear of the absorbers.
        let pad = 0.16 * C * 1000. / p.stop_mhz;
        let lo = std::array::from_fn(|d| nearest(&g.axes[d], bottom[d] - pad).max(g.pml + 3));
        let hi =
            std::array::from_fn(|d| nearest(&g.axes[d], top[d] + pad).min(dims[d] - g.pml - 4));
        if (0..3).any(|d| {
            lo[d] + 2 >= hi[d]
                || g.axes[d][lo[d] + 1] >= bottom[d]
                || g.axes[d][hi[d] - 1] <= top[d]
        }) {
            return Err("材料和吸收边界之间没有足够的自由空间放置远场积分面".into());
        }
        let mut rows: Vec<_> = p
            .artwork()
            .into_iter()
            .map(|l| (l.name, nearest(z, -l.depth_mm)))
            .collect();
        rows.sort_by_key(|entry| std::cmp::Reverse(entry.1));
        rows.dedup_by_key(|entry| entry.1);
        // Bound both the host memory and serialized field map. Sampling is
        // restricted to display planes. Every closed-surface cell contributes.
        let side = ((210_000 / rows.len().max(1)) as f64).sqrt().min(224.) as usize;
        let display = |a: &[f64], end: f64| {
            let i = nearest(a, 0.);
            let n = nearest(a, end) - i;
            let count = n.min(side);
            (0..count)
                .map(|j| i + (2 * j + 1) * n / (2 * count))
                .collect::<Vec<_>>()
        };
        let (xs, ys) = (display(x, s.width_mm), display(y, s.height_mm));
        let mut offset = vec![u32::MAX; g.coeff.len()];
        let mut mark = |i| {
            offset[i] = 0;
        };
        faces(lo, hi, |q, d, u, v, _| {
            let i = at(q, stride);
            for t in [0, stride[u], stride[v]] {
                mark(i + t);
                mark(i + t - stride[d]);
            }
        });
        for &(_, k) in &rows {
            for &j in &ys {
                for &i in &xs {
                    let base = at([i, j, k], stride);
                    for t in [0, 1, x.len(), x.len() + 1] {
                        for level in [base - stride[2], base, base + stride[2]] {
                            mark(level + t);
                        }
                    }
                }
            }
        }
        if p.precision.is_some() {
            // The loss integral must see every material edge. The gradient
            // estimator uses unthinned complex fields inside the physical PCB.
            let [a, b] = extents(p, g);
            for k in a[2]..=b[2] {
                for j in a[1]..=b[1] {
                    for i in a[0]..=b[0] {
                        mark(at([i, j, k], stride));
                    }
                }
            }
            for i in 0..g.coeff.len() {
                if (0..3).any(|d| g.coeff[i][d] > 0. && decay(g, i, d) < 1.) {
                    mark(i);
                }
            }
        }
        let mut indices = vec![];
        for (i, v) in offset.iter_mut().enumerate() {
            if *v == 0 {
                *v = indices.len() as u32;
                indices.push(i as u32);
            }
        }
        if indices.len() > 5_000_000 {
            return Err("场观测缓冲区超限，请降低网格档位".into());
        }
        let values = vec![[[0.; 4]; 4]; indices.len()];
        Ok(Self {
            indices,
            values,
            offset,
            stride,
            lo,
            hi,
            rows,
            xs,
            ys,
            ..Self::default()
        })
    }

    pub fn make_phases(&mut self, p: &Pcb, g: &Grid, n: usize) {
        if self.indices.is_empty() {
            return;
        }
        // Keep at least 64 samples per shortest RF cycle. The voltage DFT
        // remains at the native time step. Never accumulate in the CPML.
        self.interval = (1000. / (64. * p.stop_mhz * g.dt)).clamp(1., 8.) as u32;
        let step = -TAU * p.target_mhz * g.dt / 1000.;
        self.phasors = (0..n)
            .map(|i| {
                let (ei, er) = ((i as f64 + 0.5) * step).sin_cos();
                let (hi, hr) = (i as f64 * step).sin_cos();
                [er as f32, ei as f32, hr as f32, hi as f32]
            })
            .collect();
    }

    fn raw(&self, idx: usize, d: usize, magnetic: bool) -> Z {
        let q = &self.values[self.offset[idx] as usize];
        let i = if magnetic { 2 } else { 0 };
        Z::new(q[i][d] as f64, q[i + 1][d] as f64)
    }

    fn maps(&self, g: &Grid, scale: Z, bottom_mm: f64) -> Vec<FieldPlane> {
        let [x, y, z] = &g.axes;
        let [_, sy, sz] = self.stride;
        let middle = |a: &[f64], v: &[usize]| v.iter().map(|&i| (a[i] + a[i + 1]) * 0.5).collect();
        self.rows
            .iter()
            .map(|(name, k)| {
                let mut map = FieldPlane {
                    name: name.clone(),
                    depth_mm: -z[*k],
                    x_mm: middle(x, &self.xs),
                    y_mm: middle(y, &self.ys),
                    e_v_m: vec![],
                    h_a_m: vec![],
                    j_a_m: vec![],
                };
                for &j in &self.ys {
                    for &i in &self.xs {
                        let q = at([i, j, *k], self.stride);
                        // Sample at the adjacent cell centre, towards +z except
                        // at the outer bottom foil, where the air side is -z.
                        let m = if (z[*k] + bottom_mm).abs() < 1e-8 {
                            q - sz
                        } else {
                            q
                        };
                        let e = |t, d| self.raw(m + t, d, false);
                        let h = |t, d| self.raw(m + t, d, true);
                        let electric = [
                            (e(0, 0) + e(sy, 0) + e(sz, 0) + e(sy + sz, 0)) * 0.25,
                            (e(0, 1) + e(1, 1) + e(sz, 1) + e(1 + sz, 1)) * 0.25,
                            (e(0, 2) + e(1, 2) + e(sy, 2) + e(sy + 1, 2)) * 0.25,
                        ];
                        let magnetic = [
                            (h(0, 0) + h(1, 0)) * 0.5,
                            (h(0, 1) + h(sy, 1)) * 0.5,
                            (h(0, 2) + h(sz, 2)) * 0.5,
                        ];
                        // Net planar sheet current n × (H_above - H_below).
                        let jump = |a: usize, d| {
                            if g.is_metal(a, d) {
                                self.raw(a, 1 - d, true) - self.raw(a - sz, 1 - d, true)
                            } else {
                                Z::ZERO
                            }
                        };
                        let sheet = [
                            -(jump(q, 0) + jump(q + sy, 0)) * 0.5,
                            (jump(q, 1) + jump(q + 1, 1)) * 0.5,
                            Z::ZERO,
                        ];
                        let factor = scale.norm() * 1000.;
                        map.e_v_m.push((mag(electric) * factor) as f32);
                        map.h_a_m.push((mag(magnetic) * factor / ETA) as f32);
                        map.j_a_m.push((mag(sheet) * factor / ETA) as f32);
                    }
                }
                map
            })
            .collect()
    }
    fn huygens(&self, g: &Grid, scale: Z) -> (Vec<Surface>, f64) {
        let mut cells = vec![];
        let mut flux = 0.;
        faces(self.lo, self.hi, |q, d, u, v, n| {
            let i = at(q, self.stride);
            let s = self.stride;
            let normal = &g.axes[d];
            let k = q[d];
            let w = (normal[k] - normal[k - 1]) / (normal[k + 1] - normal[k - 1]);
            // Cell-centred tangential E and H, using dual offsets in H.
            let e = |t, o| (self.raw(i, t, false) + self.raw(i + s[o], t, false)) * scale * 0.5;
            let h = |t: usize| {
                let pair = |a: usize| self.raw(a, t, true) + self.raw(a + s[t], t, true);
                ((1. - w) * pair(i - s[d]) + w * pair(i)) * scale * 0.5
            };
            let (eu, ev, hu, hv) = (e(u, v), e(v, u), h(u), h(v));
            let len = |a: usize| g.axes[a][q[a] + 1] - g.axes[a][q[a]];
            let area = n * len(u) * len(v);
            // E in V/mm, eta H in V/mm. Integrating over mm² cancels
            // the length conversion in flux; k below is in radians/mm.
            flux += 0.5 * area * (eu * hv.conj() - ev * hu.conj()).re / ETA;
            cells.push(Surface {
                q,
                u,
                v,
                ju: -area * hv,
                jv: area * hu,
                mu: area * ev,
                mv: -area * eu,
            });
        });
        (cells, flux)
    }
    pub fn process(
        &self,
        p: &Pcb,
        g: &Grid,
        target: &Point,
        source: &[f32],
        tail: f64,
        geometry: &Geometry,
    ) -> Result<Fields, String> {
        let omega = -TAU * p.target_mhz * g.dt / 1000.;
        let vs: Z = source
            .iter()
            .enumerate()
            .map(|(n, v)| Z::from_polar(1., n as f64 * omega) * f64::from(*v))
            .sum();
        if vs.norm() < 1e-8
            || self
                .values
                .iter()
                .flatten()
                .flatten()
                .any(|v| !v.is_finite())
        {
            return Err("目标频点的场或源频谱无效".into());
        }
        let scale = (8. * p.z0_ohm).sqrt() * self.interval as f64 / vs;
        let (cells, flux_w) = self.huygens(g, scale);
        let accepted_w = 1. - target.s11_re.powi(2) - target.s11_im.powi(2);
        let (theta_deg, phi_deg) = (angles(37), angles(72));
        let k = TAU * p.target_mhz / (C * 1000.);
        let samples = pattern(&cells, &g.axes, k, &theta_deg, &phi_deg);
        let intensities = intensities(&samples);
        let radiation = Radiation {
            kind: "radiation",
            // Keep phase referred to the PCB coordinate origin. The surface
            // integral already includes the source offsets within this PCB.
            phase_center_mm: [0.; 3],
            fields: samples
                .into_iter()
                .enumerate()
                .map(|(i, [et, ep])| PolarizedField {
                    hz: p.target_mhz * 1e6,
                    azimuth_deg: phi_deg[i % phi_deg.len()],
                    elevation_deg: 90. - theta_deg[i / phi_deg.len()],
                    e_theta_v_m: [et.re, et.im],
                    e_phi_v_m: [ep.re, ep.im],
                })
                .collect(),
        };
        let radiated_w = integrate(&intensities, &theta_deg, phi_deg.len());
        if !(radiated_w > 1e-18 && radiated_w.is_finite() && flux_w.is_finite() && accepted_w > 0.)
        {
            return Err("远场积分功率过小或无效，请检查端口和网格".into());
        }
        let db = |ref_w: f64| {
            intensities
                .iter()
                .map(|u| 10. * (4. * PI * u / ref_w).max(1e-20).log10())
                .collect::<Vec<_>>()
        };
        let directivity_dbi = db(radiated_w);
        let gain_dbi = db(accepted_w);
        let realized_gain_dbi = db(1.);
        let peak = |a: &[f64]| a.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let efficiency_pct = 100. * radiated_w / accepted_w;
        let power_error_pct = 100. * (flux_w - radiated_w).abs() / radiated_w;
        let mut warnings = vec![];
        if tail >= -40. {
            warnings.push("端口时域尾部未衰减".into());
        }
        if !geometry.pass {
            warnings.push("网格几何有未解析项".into());
        }
        if efficiency_pct > 100. {
            warnings.push("辐射功率超过接受功率，请核查激励、时窗和网格".into());
        }
        if power_error_pct > 5. || flux_w <= 0. {
            warnings.push("球面积分与闭面通量相差超过 5%".into());
        }
        let (balance, candidates) = if let Some(spec) = &p.precision {
            let budget = self.balance(p, g, scale, accepted_w, radiated_w)?;
            if budget.residual_pct > 1. {
                warnings.push("端口接受功率、耗散与辐射之差超过 1%".into());
            }
            (Some(budget), self.mark_cells(p, g, spec.refine_pct))
        } else {
            (None, Default::default())
        };
        let pos = |q: Index| std::array::from_fn(|d| g.axes[d][q[d]]);
        Ok(Fields {
            mhz: p.target_mhz,
            radiation,
            theta_deg,
            phi_deg,
            peak_directivity_dbi: peak(&directivity_dbi),
            peak_gain_dbi: peak(&gain_dbi),
            peak_realized_gain_dbi: peak(&realized_gain_dbi),
            directivity_dbi,
            gain_dbi,
            realized_gain_dbi,
            accepted_w,
            radiated_w,
            flux_w,
            efficiency_pct,
            power_error_pct,
            balance,
            candidates,
            reliable: warnings.is_empty(),
            warnings,
            planes: self.maps(g, scale, p.substrate.thickness_mm),
            box_mm: [pos(self.lo), pos(self.hi)],
            sample_interval: self.interval,
        })
    }
}

struct Surface {
    q: Index,
    u: usize,
    v: usize,
    ju: Z,
    jv: Z,
    mu: Z,
    mv: Z,
}
fn angles(n: usize) -> Vec<f64> {
    (0..n).map(|i| 5. * i as f64).collect()
}
fn integrate(data: &[f64], theta: &[f64], nphi: usize) -> f64 {
    let half = 0.5 * (theta[1] - theta[0]).to_radians();
    theta
        .iter()
        .zip(data.chunks_exact(nphi))
        .map(|(angle, row)| {
            let t = angle.to_radians();
            let weight = (t - half).max(0.).cos() - (t + half).min(PI).cos();
            row.iter().sum::<f64>() * weight * TAU / nphi as f64
        })
        .sum()
}

fn intensities(samples: &[[Z; 2]]) -> Vec<f64> {
    samples
        .iter()
        .map(|[et, ep]| (et.norm_sqr() + ep.norm_sqr()) / (2. * ETA))
        .collect()
}

fn pattern(
    cells: &[Surface],
    axes: &[Vec<f64>; 3],
    k: f64,
    theta: &[f64],
    phi: &[f64],
) -> Vec<[Z; 2]> {
    let mut data = vec![[Z::ZERO; 2]; theta.len() * phi.len()];
    // Peak E at 1 m, exp(+jwt). k [rad/mm] times the integrated equivalent
    // currents [V mm] gives volts. Apply propagation over 1000 mm once.
    let factor = -Z::I * (k / (4. * PI)) * Z::from_polar(1., -1000. * k);
    let workers = std::thread::available_parallelism().map_or(1, |v| v.get().min(6));
    let size = data.len().div_ceil(workers);
    std::thread::scope(|scope| {
        for (batch, chunk) in data.chunks_mut(size).enumerate() {
            scope.spawn(move || {
                for (i, out) in chunk.iter_mut().enumerate() {
                    let idx = batch * size + i;
                    let (st, ct) = theta[idx / phi.len()].to_radians().sin_cos();
                    let (sp, cp) = phi[idx % phi.len()].to_radians().sin_cos();
                    let r = [st * cp, st * sp, ct];
                    // Separable phase factors on the nonuniform tensor grid.
                    let phases: [Vec<[Z; 2]>; 3] = std::array::from_fn(|d| {
                        axes[d]
                            .windows(2)
                            .map(|pair| {
                                [
                                    Z::from_polar(1., k * r[d] * pair[0]),
                                    Z::from_polar(1., k * r[d] * 0.5 * (pair[0] + pair[1])),
                                ]
                            })
                            .collect()
                    });
                    let (mut j, mut m) = ([Z::ZERO; 3], [Z::ZERO; 3]);
                    for c in cells {
                        let d = 3 - c.u - c.v;
                        let w = phases[0][c.q[0]][usize::from(d != 0)]
                            * phases[1][c.q[1]][usize::from(d != 1)]
                            * phases[2][c.q[2]][usize::from(d != 2)];
                        j[c.u] += c.ju * w;
                        j[c.v] += c.jv * w;
                        m[c.u] += c.mu * w;
                        m[c.v] += c.mv * w;
                    }
                    // e^(+jwt): E_infinity is proportional to J_transverse - r × M.
                    let dot = r[0] * j[0] + r[1] * j[1] + r[2] * j[2];
                    let e: Vector = std::array::from_fn(|d| {
                        let (u, v) = ((d + 1) % 3, (d + 2) % 3);
                        j[d] - r[d] * dot - r[u] * m[v] + r[v] * m[u]
                    });
                    *out = [
                        factor * (ct * (cp * e[0] + sp * e[1]) - st * e[2]),
                        factor * (-sp * e[0] + cp * e[1]),
                    ];
                }
            });
        }
    });
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refinement_follows_complex_fields_and_preserves_drive() {
        let mut p: Pcb =
            serde_json::from_str(include_str!("../../examples/patch.emcraft")).unwrap();
        p.precision = Some(Default::default());
        p.mesh = super::super::Mesh::Preview;
        let g = Grid::new(&p).unwrap();
        let mut probes = Probes::prepare(&p, &g).unwrap();
        let [lo, hi] = extents(&p, &g);
        assert!(probes.mark_cells(&p, &g, 6.).iter().all(Vec::is_empty));
        let at_x = |i: usize| at([i, (lo[1] + hi[1]) / 2, lo[2]], probes.stride);
        let mid = (lo[0] + hi[0]) / 2;
        let widest = |range: std::ops::Range<usize>| {
            let dx = |i: usize| g.axes[0][i + 1] - g.axes[0][i];
            range
                .filter(|&i| !g.at_drive(0, i))
                .max_by(|&i, &j| dx(i).total_cmp(&dx(j)))
                .unwrap()
        };
        for (i, component) in [(widest(lo[0] + 1..mid - 1), 0), (widest(mid + 1..hi[0]), 3)] {
            let idx = probes.offset[at_x(i)] as usize;
            probes.values[idx][component][1] = 1.;
            let marks = probes.mark_cells(&p, &g, 1.);
            assert_eq!(marks[0].len(), 1);
            assert!((g.axes[0][i - 1]..g.axes[0][i + 1]).contains(&marks[0][0]));
            for (d, axis) in g.axes.iter().enumerate().take(2) {
                assert!(
                    marks[d]
                        .iter()
                        .all(|x| !g.at_drive(d, axis.partition_point(|y| y < x) - 1))
                );
            }
            probes.values[idx][component][1] = 0.;
        }
    }

    #[test]
    fn equal_intensity_covers_four_pi_including_polar_caps() {
        let theta = angles(37);
        assert!((integrate(&vec![1.; 37 * 72], &theta, 72) - 4. * PI).abs() < 1e-13);
    }

    fn source(j: Z, m: Z) -> Surface {
        Surface {
            q: [0; 3],
            u: 0,
            v: 1,
            ju: j,
            jv: Z::ZERO,
            mu: Z::ZERO,
            mv: m,
        }
    }

    #[test]
    fn infinitesimal_current_element_has_sine_squared_power_and_1_5_directivity() {
        let axes = [vec![-1., 1.], vec![-3., 3.], vec![0., 0.1]];
        let theta = angles(37);
        let phi = angles(72);
        let k = 1.7;
        let u = intensities(&pattern(&[source(Z::I, Z::ZERO)], &axes, k, &theta, &phi));
        let broadside = k * k / (32. * PI * PI * ETA);
        for (i, angle) in theta.iter().enumerate() {
            for (j, az) in phi.iter().enumerate() {
                let expected = 1. - (angle.to_radians().sin() * az.to_radians().cos()).powi(2);
                assert!((u[i * 72 + j] / broadside - expected).abs() < 1e-12);
            }
        }
        let d = 4. * PI * broadside / integrate(&u, &theta, phi.len());
        assert!((d - 1.5).abs() < 0.001);
    }

    #[test]
    fn polarization_and_phase_are_referred_to_origin_at_one_metre() {
        // X current at z = +2 mm. Along +Z, E_theta at phi=0 and
        // -E_phi at phi=90 are the same Cartesian field.
        let axes = [vec![-1., 1.], vec![-1., 1.], vec![2., 3.]];
        let k = 0.173;
        let fields = pattern(
            &[source(Z::ONE, Z::ZERO)],
            &axes,
            k,
            &[0., 180.],
            &[0., 90.],
        );
        let expected = |r| Z::from_polar(k / (4. * PI), -PI / 2. - k * r);
        assert!((fields[0][0] - expected(998.)).norm() < 1e-14);
        assert!(fields[0][1].norm() < 1e-14);
        assert!((fields[1][1] + expected(998.)).norm() < 1e-14);
        assert!((fields[2][0] + expected(1002.)).norm() < 1e-14);
    }

    #[test]
    fn huygens_pair_is_unidirectional_and_separated_sources_cancel_on_axis() {
        let k = PI;
        let axes = [vec![-1., 1.], vec![-1., 1.], vec![0., 1., 2.]];
        let front = source(Z::ONE, Z::ONE);
        let u = intensities(&pattern(&[front], &axes, k, &[0., 90., 180.], &[0.]));
        assert!((u[0] / u[1] - 4.).abs() < 1e-12);
        assert!(u[2] < 1e-28);
        let mut second = source(Z::ONE, Z::ZERO);
        second.q[2] = 1;
        let u = intensities(&pattern(
            &[source(Z::ONE, Z::ZERO), second],
            &axes,
            k,
            &[0., 90.],
            &[90.],
        ));
        assert!(u[0] < 1e-28);
        assert!((u[1] * 8. * ETA - 1.).abs() < 1e-12);
    }
}

/// Independent frequency-domain work integral from the *actual* material
/// operator. Sheet edges also carry the underlying dielectric conductance.
#[derive(Debug, Serialize)]
pub struct Balance {
    pub volume_w: f64,
    pub sheet_edges_w: f64,
    pub components_w: f64,
    pub dissipated_w: f64,
    pub residual_pct: f64,
}
fn decay(g: &Grid, i: usize, d: usize) -> f64 {
    if g.cfg.extra_loss != 0 {
        g.extra_loss[i][d] as f64
    } else {
        1. - g.cfg.loss as f64 * (1. - g.coeff[i][d] as f64)
    }
}
fn extents(p: &Pcb, g: &Grid) -> [Index; 2] {
    let sub = &p.substrate;
    [
        [0., 0., -sub.thickness_mm],
        [sub.width_mm, sub.height_mm, 0.],
    ]
    .map(|xyz| std::array::from_fn(|d| nearest(&g.axes[d], xyz[d])))
}
impl Probes {
    fn balance(
        &self,
        p: &Pcb,
        g: &Grid,
        scale: Z,
        accepted: f64,
        radiated: f64,
    ) -> Result<Balance, String> {
        let half_angle = PI * p.target_mhz * g.dt / 1000.;
        // Time midpoint averaging carries a cos(omega dt / 2) factor.
        let power = 0.5 * (scale.norm() * half_angle.cos()).powi(2);
        let mut losses = [0.; 2];
        for &node in &self.indices {
            let i = node as usize;
            let xyz = [
                i % self.stride[1],
                i % self.stride[2] / self.stride[1],
                i / self.stride[2],
            ];
            for d in 0..3 {
                let c = g.coeff[i][d] as f64;
                let damping = 1. - decay(g, i, d);
                if c <= 0. || damping <= 0. {
                    continue;
                }
                let volume = (0..3)
                    .map(|t| {
                        let j = xyz[t];
                        let a = &g.axes[t];
                        if t == d {
                            a[j + 1] - a[j]
                        } else {
                            0.5 * (a[j + 1] - a[j - 1])
                        }
                    })
                    .product::<f64>();
                // E_new = a E_old + c c0 dt curl(eta H). The equivalent
                // conductivity in S/mm is (1-a)/(c eta c0 dt).
                let sigma = damping / (c * ETA * C * g.dt);
                losses[usize::from(g.is_metal(i, d))] +=
                    power * volume * sigma * self.raw(i, d, false).norm_sqr();
            }
        }
        let mut components_w = 0.;
        for (element, branch) in p
            .components
            .iter()
            .filter(|v| v.r_ohm != 0. || v.c_pf != 0. || v.l_nh != 0.)
            .zip(&g.loads.branches)
        {
            if element.r_ohm == 0. {
                continue;
            }
            let [a, s, d, n] = branch.path;
            let v: Z = (0..n)
                .map(|j| {
                    self.raw((a + s * j) as usize, d as usize, false)
                        * g.loads.edges[(branch.offset[0] + j) as usize][0] as f64
                })
                .sum();
            let omega = 2. * half_angle.tan() / g.dt;
            let xc = if element.c_pf == 0. {
                0.
            } else {
                1000. / (omega * element.c_pf)
            };
            let z = Z::new(element.r_ohm, omega * element.l_nh - xc);
            components_w += power * element.r_ohm * (v / z).norm_sqr();
        }
        let dissipated_w = losses.iter().sum::<f64>() + components_w;
        let residual_pct = 100. * (accepted - radiated - dissipated_w).abs() / accepted;
        if !residual_pct.is_finite() {
            return Err("耗散功率积分异常".into());
        }
        Ok(Balance {
            volume_w: losses[0],
            sheet_edges_w: losses[1],
            components_w,
            dissipated_w,
            residual_pct,
        })
    }

    // Allocate grid planes by an area-integrated complex field jump and a
    // wavelength term. Each axis competes on its own. H is stored as eta H.
    // This evaluates the volume, not the downsampled maps in the UI.
    fn mark_cells(&self, p: &Pcb, g: &Grid, fraction: f64) -> [Vec<f64>; 3] {
        let [a, b] = extents(p, g);
        let mut score: [Vec<f64>; 3] = std::array::from_fn(|d| vec![0.; b[d] - a[d]]);
        let k0 = TAU * p.target_mhz / (1000. * C);
        for k in a[2]..b[2] {
            for j in a[1]..b[1] {
                for i in a[0]..b[0] {
                    let q = [i, j, k];
                    let node = at(q, self.stride);
                    let width: [f64; 3] =
                        std::array::from_fn(|d| g.axes[d][q[d] + 1] - g.axes[d][q[d]]);
                    let volume = width.iter().product::<f64>();
                    let u = &self.values[self.offset[node] as usize];
                    for d in 0..3 {
                        let v = &self.values[self.offset[node + self.stride[d]] as usize];
                        let mut jump = 0.;
                        let mut energy = 0.;
                        for n in 0..4 {
                            for t in 0..3 {
                                let er = if n < 2 {
                                    let inv = g.coeff[node][t] as f64;
                                    if inv > 0. && !g.is_metal(node, t) {
                                        (1. / inv).min(25.)
                                    } else {
                                        1.
                                    }
                                } else {
                                    1.
                                };
                                let (l, r) = (u[n][t] as f64, v[n][t] as f64);
                                jump += er * (l - r).powi(2);
                                energy += er * 0.5 * (l * l + r * r);
                            }
                        }
                        score[d][q[d] - a[d]] += volume * (jump + (k0 * width[d]).powi(2) * energy);
                    }
                }
            }
        }
        std::array::from_fn(|d| {
            let axis = &g.axes[d];
            let budget = (score[d].len() as f64 * fraction / 100.).ceil() as usize;
            let max_width = axis[a[d]..=b[d]]
                .windows(2)
                .map(|u| u[1] - u[0])
                .fold(0., f64::max);
            let mut rank: Vec<_> = score[d]
                .iter()
                .enumerate()
                .filter_map(|(o, &v)| {
                    let i = o + a[d];
                    let (x, y) = (axis[i], axis[i + 1]);
                    // Do not force a vanishing Courant step or repeatedly resolve
                    // the singular port edge at the expense of all other cells.
                    if g.at_drive(d, i)
                        || v <= 0.
                        || !v.is_finite()
                        || y - x < 0.55 * max_width.min(2. * g.min_step[d])
                    {
                        return None;
                    }
                    if d == 2
                        && !p.precision.as_ref().is_some_and(|s| s.coupled_port)
                        && y > -p.substrate.reference_depth_mm + 1e-9
                    {
                        return None;
                    }
                    Some((v, (x + y) * 0.5))
                })
                .collect();
            rank.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.total_cmp(&b.1)));
            rank.into_iter().take(budget).map(|t| t.1).collect()
        })
    }
}
