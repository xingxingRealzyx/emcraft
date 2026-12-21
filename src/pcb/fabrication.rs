//! Planar material stack. Depth is positive downwards from the top copper datum.
//! The Yee lattice keeps its original layer coordinates and time step.
use super::{
    Kind, Pcb,
    mesh::{ETA, nearest},
};
use num_complex::Complex64;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Fabrication {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dielectrics: Vec<DielectricLayer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copper: Option<Copper>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_mask: Option<Mask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottom_mask: Option<Mask>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DielectricLayer {
    pub name: String,
    pub thickness_mm: f64,
    pub er: f64,
    pub loss_tangent: f64,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Copper {
    pub thickness_um: f64,
    pub conductivity_s_m: f64,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mask {
    pub thickness_um: f64,
    pub er: f64,
    pub loss_tangent: f64,
}

#[derive(Debug, Serialize)]
pub struct Diagnostics {
    pub center_mhz: f64,
    pub dielectric_count: usize,
    pub skin_depth_um: Option<f64>,
    pub sheet_ohm: Option<f64>,
    pub foil_edges: usize,
    pub normal_edges: usize,
}

impl Copper {
    /// Real part of the finite slab self impedance, at one frequency.
    /// Use the analytic DC and thick-conductor limits to avoid cancellation/overflow.
    pub fn surface(&self, mhz: f64) -> (f64, f64) {
        let sigma = self.conductivity_s_m;
        let delta = 1. / (PI * mhz * 1e6 * (4e-7 * PI) * sigma).sqrt();
        let t = self.thickness_um * 1e-6;
        let x = t / delta;
        let sheet = if x < 1e-3 {
            (1. + 4. * x.powi(4) / 45.) / (t * sigma)
        } else if x >= 20. {
            1. / (sigma * delta)
        } else {
            let u = 2. * x;
            (u.sinh() + u.sin()) / ((u.cosh() - u.cos()) * sigma * delta)
        };
        (delta * 1e6, sheet)
    }
}

impl Fabrication {
    pub(super) fn diagnostics(&self, center_mhz: f64) -> Diagnostics {
        let surface = self.copper.map(|c| c.surface(center_mhz));
        Diagnostics {
            center_mhz,
            dielectric_count: self.dielectrics.len().max(1),
            skin_depth_um: surface.map(|s| s.0),
            sheet_ohm: surface.map(|s| s.1),
            foil_edges: 0,
            normal_edges: 0,
        }
    }
    pub(super) fn max_er(&self, base: f64) -> f64 {
        let substrate = if self.dielectrics.is_empty() {
            base
        } else {
            self.dielectrics.iter().map(|d| d.er).fold(1., f64::max)
        };
        [self.top_mask, self.bottom_mask]
            .into_iter()
            .flatten()
            .map(|m| m.er)
            .fold(substrate, f64::max)
    }
}

impl Pcb {
    pub(super) fn check_fabrication(&self) -> Result<(), String> {
        let Some(f) = &self.fabrication else {
            return Ok(());
        };
        let valid = |er: f64, tan: f64| (1.0..=25.).contains(&er) && (0.0..=0.25).contains(&tan);
        let s = &self.substrate;
        if f.dielectrics.len() > 32 {
            return Err("介质叠层最多 32 层".into());
        }
        let mut thickness = 0.;
        for d in &f.dielectrics {
            if d.name.trim().is_empty()
                || d.name.chars().count() > 90
                || d.name.chars().any(char::is_control)
                || !(d.thickness_mm > 0. && d.thickness_mm.is_finite())
                || !valid(d.er, d.loss_tangent)
            {
                return Err("介质层需有名称、正厚度、相对介电常数 1–25 和损耗角正切 0–0.25".into());
            }
            thickness += d.thickness_mm;
        }
        if !f.dielectrics.is_empty() && (thickness - s.thickness_mm).abs() > 1e-8 {
            return Err(format!("介质层合计 {thickness:.6} mm，与基板厚度不符"));
        }
        for mask in [f.top_mask, f.bottom_mask].into_iter().flatten() {
            if !(0.1..=200.).contains(&mask.thickness_um) || !valid(mask.er, mask.loss_tangent) {
                return Err("阻焊厚度须为 0.1–200 µm，相对介电常数 1–25，损耗角正切 0–0.25".into());
            }
        }
        for body in self
            .environment
            .iter()
            .filter(|b| b.kind == Kind::Dielectric)
        {
            let [x, y, z, u, v, w] = body.bounds_mm;
            if x < s.width_mm
                && y < s.height_mm
                && u > 0.
                && v > 0.
                && z < f.top_mask.map_or(0., |m| m.thickness_um * 0.001)
                && w > -s.thickness_mm - f.bottom_mask.map_or(0., |m| m.thickness_um * 0.001)
            {
                return Err("外部介质不能与阻焊重叠".into());
            }
        }
        if let Some(c) = f.copper {
            if !(0.1..=500.).contains(&c.thickness_um) || !(1e3..=1e8).contains(&c.conductivity_s_m)
            {
                return Err("铜厚须为 0.1–500 µm，电导率为 10³–10⁸ S/m".into());
            }
            let mut depths = vec![0., s.reference_depth_mm];
            depths.extend(self.layers.iter().map(|l| l.depth_mm));
            depths.sort_by(f64::total_cmp);
            depths.dedup();
            let last = *depths.last().unwrap();
            if last < s.thickness_mm && s.thickness_mm - last <= c.thickness_um * 0.0005 {
                return Err("埋层铜箔不能穿出基板底面".into());
            }
            if depths
                .windows(2)
                .any(|pair| pair[1] - pair[0] <= c.thickness_um * 0.001)
            {
                return Err("铜厚必须小于相邻铜层中心面的距离".into());
            }
        }
        Ok(())
    }
}

// An entry stores the excess electric denominator and the loss contribution.
// The adjacent layers add in parallel for tangential E, in series for normal D.
#[derive(Clone, Copy, Default)]
pub(super) struct Material {
    pub excess: f64,
    pub loss: f64,
}

impl Material {
    fn from_complex(e: Complex64, half_omega_dt: f64) -> Self {
        let loss = (-e.im * half_omega_dt).max(0.);
        Self {
            excess: (e.re - 1.).max(0.) + loss,
            loss,
        }
    }
}

// Electric edges retain their original metric for Maxwell's circulation.
// Map the dielectric part of the column to its physical extent between the
// two facing foil surfaces. Each edge carries its own series impedance.
fn compressed_column(
    p: &Pcb,
    z: &[f64],
    half: f64,
    half_omega_dt: f64,
) -> Option<Vec<[Material; 4]>> {
    if !p.precision.as_ref().is_some_and(|v| v.conformal) {
        return None;
    }
    let layers = &p.fabrication.as_ref()?.dielectrics;
    if !layers
        .windows(2)
        .any(|s| s[0].er != s[1].er || s[0].loss_tangent != s[1].loss_tangent)
    {
        return None;
    }
    let start = z[0];
    let height = z[z.len() - 1] - start;
    let row = z
        .windows(2)
        .map(|edge| {
            std::array::from_fn(|ends: usize| {
                let lower = half * (ends & 1) as f64;
                let upper = half * (ends >> 1) as f64;
                let map = |u: f64| start + lower + (u - start) * (1. - (lower + upper) / height);
                let (lo, hi) = (map(edge[0]), map(edge[1]));
                let mut inv = Complex64::new(0., 0.);
                let mut top = 0.;
                for (n, layer) in layers.iter().enumerate() {
                    let bottom = if n + 1 == layers.len() {
                        -p.substrate.thickness_mm
                    } else {
                        top - layer.thickness_mm
                    };
                    let dz = (hi.min(top) - lo.max(bottom)).max(0.);
                    inv += dz / Complex64::new(layer.er, -layer.er * layer.loss_tangent);
                    top = bottom;
                }
                Material::from_complex((edge[1] - edge[0]) / inv, half_omega_dt)
            })
        })
        .collect();
    Some(row)
}

pub(super) fn profile(p: &Pcb, z: &[f64], half_omega_dt: f64) -> Option<Vec<[Material; 2]>> {
    let f = p.fabrication.as_ref()?;
    if f.dielectrics.is_empty() && f.top_mask.is_none() && f.bottom_mask.is_none() {
        return None;
    }
    let s = &p.substrate;
    let mut intervals = Vec::new();
    let mut add = |lo: f64, hi: f64, er: f64, tan: f64| {
        intervals.push((lo, hi, Complex64::new(er, -er * tan)));
    };
    if f.dielectrics.is_empty() {
        add(-s.thickness_mm, 0., s.er, s.loss_tangent);
    } else {
        let mut top = 0.;
        for (i, layer) in f.dielectrics.iter().enumerate() {
            let bottom = if i + 1 == f.dielectrics.len() {
                -s.thickness_mm
            } else {
                top - layer.thickness_mm
            };
            add(bottom, top, layer.er, layer.loss_tangent);
            top = bottom;
        }
    }
    if let Some(m) = f.top_mask {
        add(0., m.thickness_um * 0.001, m.er, m.loss_tangent);
    }
    if let Some(m) = f.bottom_mask {
        add(
            -s.thickness_mm - m.thickness_um * 0.001,
            -s.thickness_mm,
            m.er,
            m.loss_tangent,
        );
    }
    let effective = |lo: f64, hi: f64, normal: bool| {
        let mut total = Complex64::new(1., 0.);
        for &(a, b, eps) in &intervals {
            let overlap = hi.min(b) - lo.max(a);
            if overlap > 0. {
                let value = if normal { eps.inv() } else { eps };
                total += (value - 1.) * (overlap / (hi - lo));
            }
        }
        let e = if normal { total.inv() } else { total };
        Material::from_complex(e, half_omega_dt)
    };
    let mut row = vec![[Material::default(); 2]; z.len()];
    for k in 1..z.len() - 1 {
        row[k] = [
            effective((z[k - 1] + z[k]) * 0.5, (z[k] + z[k + 1]) * 0.5, false),
            effective(z[k], z[k + 1], true),
        ];
    }
    Some(row)
}

// During rasterization use a negative coefficient for board foil only.
// PEC bodies, solid via barrels and shorts override the temporary flag with zero.
pub(super) fn mark(v: &mut f32, finite: bool) {
    *v = if finite { -v.abs() } else { 0. };
}

#[derive(Default)]
pub(super) struct Sheet(Vec<(usize, f32)>);

impl Sheet {
    // Leave PEC zeros in place until port and component contact testing is complete.
    pub(super) fn prepare(
        p: &Pcb,
        axes: [&[f64]; 3],
        cdt: f64,
        coeff: &mut [[f32; 4]],
        decay: &mut [[f32; 4]],
        diagnostics: &mut Option<Diagnostics>,
        widths: Option<&std::collections::HashMap<usize, f64>>,
    ) -> Self {
        let Some(copper) = p.fabrication.as_ref().and_then(|f| f.copper) else {
            return Self::default();
        };
        let report = diagnostics.as_mut().unwrap();
        let rs = report.sheet_ohm.unwrap();
        let [x, y, z] = axes;
        let nx = x.len();
        let plane = nx * y.len();
        let mut sheets = vec![];
        let mut planes = vec![nearest(z, -p.substrate.thickness_mm)];
        for (k, row) in coeff.chunks_exact_mut(plane).enumerate() {
            let start = sheets.len();
            for (node, v) in row.iter_mut().enumerate() {
                let i = k * plane + node;
                for d in 0..2 {
                    if v[d] >= 0. {
                        continue;
                    }
                    let c = -f64::from(v[d]);
                    // The Yee dual height is (z[k+1]-z[k-1])/2. Integrate
                    // surface conductance using the time-centered E field.
                    let width = widths
                        .and_then(|w| w.get(&(2 * i + d)))
                        .copied()
                        .unwrap_or(1.);
                    let q = c * cdt * ETA * width / ((z[k + 1] - z[k - 1]) * rs);
                    sheets.push((2 * i + d, (c / (1. + q)) as f32));
                    decay[i][d] = ((f64::from(decay[i][d]) - q) / (1. + q)) as f32;
                    v[d] = 0.;
                    v[3] += (1 << d) as f32;
                }
            }
            if sheets.len() != start && planes.last() != Some(&k) {
                planes.push(k);
            }
        }
        report.foil_edges = sheets.len();

        // The datum is the foil midplane. Compress the dielectric column
        // between successive layer datums by half the thickness at each
        // covered end. Uniform compression preserves series capacitance for
        // a homogeneous slab without adding micron-scale CFL restrictions.
        let covered = |c: &[[f32; 4]], i: usize| {
            c[i][3] != 0. || (c[i - 1][3] as u8 & 1) != 0 || (c[i - nx][3] as u8 & 2) != 0
        };
        let area_fraction = |axis: &[f64], i: usize, size: f64| {
            let lo = (axis[i - 1] + axis[i]) * 0.5;
            let hi = (axis[i] + axis[i + 1]) * 0.5;
            (hi.min(size) - lo.max(0.)).max(0.) / (hi - lo)
        };
        let half_omega_dt = PI * report.center_mhz * cdt / (1000. * super::C);
        for levels in planes.windows(2) {
            let (a, b) = (levels[0], levels[1]);
            let half = copper.thickness_um * 0.0005 / (z[b] - z[a]);
            let profile =
                compressed_column(p, &z[a..=b], copper.thickness_um * 0.0005, half_omega_dt);
            for j in 1..y.len() - 1 {
                for i in 1..nx - 1 {
                    let ij = j * nx + i;
                    let lower = usize::from(covered(coeff, a * plane + ij));
                    let upper = usize::from(covered(coeff, b * plane + ij));
                    let ends = lower + upper;
                    if ends == 0 {
                        continue;
                    }
                    let ratio = (1. - ends as f64 * half) as f32;
                    for k in a..b {
                        let index = k * plane + ij;
                        let v = &mut coeff[index][2];
                        if *v != 0. {
                            if let Some(row) = &profile {
                                let old = row[k - a][0];
                                let new = row[k - a][lower + 2 * upper];
                                let area = area_fraction(x, i, p.substrate.width_mm)
                                    * area_fraction(y, j, p.substrate.height_mm);
                                // Replace only this column's dielectric contribution.
                                // Air and neighbouring bodies share the dual area.
                                let weight = f64::from(*v) * area;
                                let den = 1. + weight * (new.excess - old.excess);
                                let loss = 1. - f64::from(decay[index][2])
                                    + 2. * weight * (new.loss - old.loss);
                                decay[index][2] = (1. - loss.max(0.) / den) as f32;
                                *v = (f64::from(*v) / den) as f32;
                            } else {
                                *v *= ratio;
                            }
                            report.normal_edges += 1;
                        }
                    }
                }
            }
        }
        Self(sheets)
    }

    pub(super) fn apply(&mut self, coeff: &mut [[f32; 4]]) {
        for (key, gain) in std::mem::take(&mut self.0) {
            coeff[key / 2][key % 2] = gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::mesh::Grid;
    fn patch() -> Pcb {
        serde_json::from_str(include_str!("../../examples/laminated-patch.emcraft")).unwrap()
    }

    #[test]
    fn thin_masks_and_non_aligned_interfaces_use_different_tangential_and_normal_means() {
        let mut p = patch();
        let f = p.fabrication.as_mut().unwrap();
        f.dielectrics.truncate(2);
        for (d, er) in f.dielectrics.iter_mut().zip([2., 4.]) {
            d.er = er;
            d.loss_tangent = 0.;
            d.thickness_mm = 0.5;
        }
        let mask = Mask {
            thickness_um: 15.,
            er: 3.,
            loss_tangent: 0.,
        };
        f.top_mask = Some(mask);
        f.bottom_mask = Some(Mask {
            thickness_um: 30.,
            ..mask
        });
        let z = [-3., -2., -1., 0., 1., 2.];
        let profile = profile(&p, &z, 0.001).unwrap();
        let eps = |k: usize, d: usize| 1. + profile[k][d].excess;
        assert!((eps(3, 0) - 1.53).abs() < 1e-12);
        assert!((eps(2, 0) - 2.56).abs() < 1e-12);
        assert!((eps(2, 1) - 1. / (0.5 / 2. + 0.5 / 4.)).abs() < 1e-12);
        assert!((eps(3, 1) - 1. / (0.985 + 0.015 / 3.)).abs() < 1e-12);
        assert!((eps(1, 1) - 1. / (0.97 + 0.03 / 3.)).abs() < 1e-12);
    }

    #[test]
    fn static_h_jump_reproduces_surface_ohms_and_thickness_reduces_the_plate_gap() {
        let mut p = patch();
        let copper = p.fabrication.as_ref().unwrap().copper.unwrap();
        p.substrate.loss_tangent = 0.;
        p.fabrication = Some(Fabrication {
            copper: Some(copper),
            ..Default::default()
        });
        let g = Grid::new(&p).unwrap();
        let [x, y, z] = &g.axes;
        let [px, py] = p.port_mm;
        let i = nearest(x, px);
        let j = nearest(y, py);
        let k = nearest(z, 0.);
        let at = |k| (k * y.len() + j) * x.len() + i;
        let v = at(k);
        let h = (z[k + 1] - z[k - 1]) * 0.5;
        assert!(g.is_metal(v, 0) && g.coeff[v][0] > 0.);
        let gain = f64::from(g.coeff[v][0]);
        let keep = f64::from(g.extra_loss[v][0]);
        assert!(keep.abs() < 1.);
        let sheet = ETA * super::super::C * g.dt / h * gain / (1. - keep);
        assert!((sheet - copper.surface(8000.).1).abs() < 1e-7);
        let inverse_capacitance: f64 = (nearest(z, -1.)..k)
            .map(|u| (z[u + 1] - z[u]) * f64::from(g.coeff[at(u)][2]))
            .sum();
        assert!((inverse_capacitance - (1. - 0.035) / p.substrate.er).abs() < 1e-7);
    }

    #[test]
    fn conductive_film_reflects_and_transmits_a_pulse_with_the_expected_sign() {
        let mut p = patch();
        let foil = Copper {
            thickness_um: 1.,
            conductivity_s_m: 1e4,
        };
        p.substrate.er = 1.;
        p.substrate.loss_tangent = 0.;
        p.fabrication = Some(Fabrication {
            copper: Some(foil),
            ..Default::default()
        });
        let g = Grid::new(&p).unwrap();
        let [x, y, z] = &g.axes;
        let k = nearest(z, 0.);
        let cell = (k * y.len() + nearest(y, 8.)) * x.len() + nearest(x, 6.);
        let gain = f64::from(g.coeff[cell][0]);
        let keep = f64::from(g.extra_loss[cell][0]);
        let s = g.dt * super::super::C * 2. / (z[k + 1] - z[k - 1]);
        // Use an actual grid edge's coefficients on an independent 1D Yee
        // line in vacuum. Integrate the separated pulses before wall echoes.
        const N: usize = 640;
        let pulse = |x: f64| (-0.5 * ((x - 160.) / 10.).powi(2)).exp();
        let mut e: [f64; N] = std::array::from_fn(|i| pulse(i as f64));
        let mut h: [f64; N] = std::array::from_fn(|i| pulse(i as f64 + 0.5 + 0.5 * s));
        let (mut incident, mut reflected, mut transmitted) = (0., 0., 0.);
        for n in 0..(306. / s).ceil() as usize {
            for i in 0..N - 1 {
                h[i] += s * (e[i] - e[i + 1]);
            }
            for i in 1..N - 1 {
                let curl = s * (h[i - 1] - h[i]);
                e[i] = if i == 320 {
                    keep * e[i] + gain * curl
                } else {
                    e[i] + curl
                };
            }
            if (n as f64) * s < 160. {
                incident += e[240];
            } else {
                reflected += e[240];
                transmitted += e[400];
            }
        }
        let gamma = -ETA / (2. * foil.surface(8000.).1 + ETA);
        assert!((reflected / incident - gamma).abs() < 1e-4);
        assert!((transmitted / incident - (1. + gamma)).abs() < 1e-4);
    }

    #[test]
    fn components_and_pec_overrides_preserve_their_contacts() {
        for input in [
            include_str!("../../examples/loaded-patch.emcraft"),
            include_str!("../../examples/series-load.emcraft"),
        ] {
            let mut p: Pcb = serde_json::from_str(input).unwrap();
            let before = Grid::new(&p).unwrap();
            p.fabrication = Some(Fabrication {
                copper: patch().fabrication.unwrap().copper,
                ..Default::default()
            });
            let after = Grid::new(&p).unwrap();
            assert_eq!(before.axes, after.axes);
            assert_eq!(before.loads.mesh.len(), after.loads.mesh.len());
            assert_eq!(before.ports, after.ports);
            for (idx, cell) in before.coeff.iter().enumerate() {
                for (d, original) in cell[..3].iter().enumerate() {
                    assert_eq!(*original == 0., after.is_metal(idx, d));
                    assert!((0.0..=1.).contains(&after.coeff[idx][d]));
                    assert!(after.extra_loss[idx][d].abs() <= 1.);
                    if d == 2 && *original == 0. {
                        assert_eq!(after.coeff[idx][d], 0.)
                    }
                }
            }
        }
    }
}
