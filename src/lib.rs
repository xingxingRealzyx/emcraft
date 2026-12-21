//! An independent free-space, centre-fed wire antenna solver.
pub mod assessment;
mod solver;

use serde::{Deserialize, Serialize};
use solver::{LIGHT, Wire};
use std::fmt::Write;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub format: String,
    pub name: String,
    pub model: String,
    pub length_mm: f64,
    pub radius_mm: f64,
    pub z0_ohm: f64,
    pub start_mhz: f64,
    pub stop_mhz: f64,
    pub points: usize,
    pub target_mhz: f64,
}

#[derive(Debug, Serialize)]
pub struct Sample {
    pub mhz: f64,
    pub r_ohm: f64,
    pub x_ohm: f64,
    pub s11_re: f64,
    pub s11_im: f64,
    pub s11_db: f64,
    pub vswr: f64,
    pub directivity_dbi: f64,
    pub realized_gain_dbi: f64,
    pub power_error: f64,
    /// U(theta) / Umax at 1 degree steps from +Z to -Z.
    pub normalized_power: Vec<f64>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub solver: &'static str,
    pub version: &'static str,
    pub project: Project,
    pub segments: usize,
    pub coarser_segments: usize,
    pub target_mesh_delta_ohm: f64,
    pub coarse_gamma: Vec<[f64; 2]>,
    pub tuning: Option<Tuning>,
    pub target: Sample,
    pub samples: Vec<Sample>,
    pub min_s11_index: usize,
    pub touchstone: String,
}

#[derive(Debug, Serialize)]
pub struct Tuning {
    pub original_length_mm: f64,
    pub original_x_ohm: f64,
    pub original_s11_db: f64,
    pub iterations: usize,
}

impl Project {
    pub fn validate(&self) -> Result<(), String> {
        if self.format != "emcraft/1" || self.model != "free_space_pec_dipole" {
            return Err("仅支持 emcraft/1 格式的自由空间理想导体对称偶极子".into());
        }
        if self.name.trim().is_empty()
            || self.name.chars().count() > 90
            || self.name.chars().any(char::is_control)
        {
            return Err("工程名称须为 1 至 90 个可见字符".into());
        }
        if !(1.0..=100_000.).contains(&self.start_mhz)
            || !(self.start_mhz..=100_000.).contains(&self.stop_mhz)
            || self.stop_mhz - self.start_mhz < 1e-6
        {
            return Err("扫频须在 1 至 100000 MHz 之间，终止频率应高于起始频率至少 1 Hz".into());
        }
        if !(self.start_mhz..=self.stop_mhz).contains(&self.target_mhz) {
            return Err("目标频率必须在扫描范围内".into());
        }
        if !(3..=501).contains(&self.points) {
            return Err("采样点数须为 3 至 501 的整数".into());
        }
        if !(1.0..=1000.).contains(&self.z0_ohm) {
            return Err("参考阻抗须在 1 至 1000 Ω 之间".into());
        }
        if !(96.0..=100_000.).contains(&(self.length_mm / self.radius_mm)) || self.radius_mm <= 0. {
            return Err("细线模型要求长度与半径均为正，总长为半径的 96 至 100000 倍".into());
        }
        let ratio = |mhz: f64| self.length_mm * mhz * 1e3 / LIGHT;
        if ratio(self.start_mhz) < 0.1 || ratio(self.stop_mhz) > 0.8 {
            return Err("请调整总长或扫频范围，使全频段内总长为波长的 0.1 至 0.8 倍".into());
        }
        Ok(())
    }

    fn segments(&self) -> usize {
        // Symmetric mesh with h >= 6a to avoid spurious thin-wire oscillations.
        2 * ((self.length_mm / (12. * self.radius_mm)).floor() as usize).min(36)
    }

    fn wire(&self) -> Wire {
        Wire::new(self.length_mm, self.radius_mm, self.segments())
    }

    pub fn solve(&self) -> Result<Report, String> {
        self.validate()?;
        let wire = self.wire();
        let target = wire.sample(self.target_mhz, self.z0_ohm)?;
        let coarser_segments = 2 * (self.segments() / 3);
        let coarse_wire = Wire::new(self.length_mm, self.radius_mm, coarser_segments);
        let coarse = coarse_wire.impedance(self.target_mhz)?;
        let mut coarse_gamma = Vec::with_capacity(self.points);
        let delta = (target.r_ohm - coarse.re).hypot(target.x_ohm - coarse.im);
        let mut samples = Vec::with_capacity(self.points);
        let mut s1p = format!(
            "! EMCraft - free-space PEC dipole, centre feed\n# MHz S RI R {}\n",
            self.z0_ohm
        );
        for i in 0..self.points {
            let mhz = self.start_mhz
                + (self.stop_mhz - self.start_mhz) * i as f64 / (self.points - 1) as f64;
            let sample = wire.sample(mhz, self.z0_ohm)?;
            let z = coarse_wire.impedance(mhz)?;
            let gamma = (z - self.z0_ohm) / (z + self.z0_ohm);
            coarse_gamma.push([gamma.re, gamma.im]);
            writeln!(
                s1p,
                "{:.12} {:.14e} {:.14e}",
                mhz, sample.s11_re, sample.s11_im
            )
            .unwrap();
            samples.push(sample);
        }
        let min_s11_index = (0..samples.len())
            .min_by(|&a, &b| samples[a].s11_db.total_cmp(&samples[b].s11_db))
            .unwrap();
        Ok(Report {
            solver: "thin-wire-efie-galerkin",
            version: env!("CARGO_PKG_VERSION"),
            project: self.clone(),
            segments: self.segments(),
            coarser_segments,
            target_mesh_delta_ohm: delta,
            coarse_gamma,
            tuning: None,
            target,
            samples,
            min_s11_index,
            touchstone: s1p,
        })
    }

    /// Locate the first X=0 crossing, not the minimum of |S11|. Only change
    /// length. A returned project must solve again under its own saved mesh.
    pub fn tune(&self) -> Result<Report, String> {
        self.validate()?;
        let original = self.wire().sample(self.target_mhz, self.z0_ohm)?;
        let mut p = self.clone();
        let lambda_mm = LIGHT / (1e3 * self.target_mhz);
        let mut lo = (0.40 * lambda_mm)
            .max(96. * self.radius_mm)
            .max(0.1 * LIGHT / (1e3 * self.start_mhz));
        let mut hi = (0.52 * lambda_mm)
            .min(100_000. * self.radius_mm)
            .min(0.8 * LIGHT / (1e3 * self.stop_mhz));
        let mut best = original.x_ohm.abs();
        let mut length = self.length_mm;
        let mut iterations = 0;
        if lo >= hi {
            return Err("目标谐振长度超出细线模型适用范围，请调整半径或扫描范围".into());
        }
        for _ in 0..32 {
            p.length_mm = (lo + hi) * 0.5;
            let x = p.wire().impedance(self.target_mhz)?.im;
            iterations += 1;
            if x.abs() < best {
                length = p.length_mm;
                best = x.abs();
            }
            if best < 1e-5 {
                break;
            }
            if x < 0. {
                lo = p.length_mm;
            } else {
                hi = p.length_mm;
            }
        }
        p.length_mm = (length * 1e9).round() / 1e9;
        let mut result = p.solve()?;
        if result.target.x_ohm.abs() > 0.05 {
            return Err("未在适用范围内得到目标谐振解，已保留原尺寸".into());
        }
        result.tuning = Some(Tuning {
            original_length_mm: self.length_mm,
            original_x_ohm: original.x_ohm,
            original_s11_db: original.s11_db,
            iterations,
        });
        Ok(result)
    }
}
pub mod pcb;
