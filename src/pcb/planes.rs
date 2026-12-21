//! Frequency-domain postprocessing. Never run a cascade a second time on
//! previously transformed samples. The PCB solution stays at its own plane.
use super::{Complex, Pcb, Point, convergence};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt::Write;

#[derive(Debug, Serialize)]
pub struct FeedPlanes {
    pub zc_ohm: f64,
    pub delay_ps: f64,
    pub board_samples: Vec<Point>,
    pub board_target: Point,
    pub connector_samples: Vec<Point>,
    pub connector_target: Point,
}

impl Point {
    pub(super) fn from_gamma(mhz: f64, gamma: Complex, z0: f64) -> Result<Self, String> {
        let rho = gamma.norm();
        let z = (1. + gamma) / (1. - gamma) * z0;
        if !z.is_finite() || rho >= 1. {
            return Err(format!("{mhz:.2} MHz 未得到无源端口解，请调整模型或网格"));
        }
        Ok(Self {
            mhz,
            r_ohm: z.re,
            x_ohm: z.im,
            s11_db: 20. * rho.max(1e-15).log10(),
            s11_re: gamma.re,
            s11_im: gamma.im,
            vswr: (1. + rho) / (1. - rho),
        })
    }

    fn gamma(&self) -> Complex {
        Complex::new(self.s11_re, self.s11_im)
    }

    // Reject inconsistent data in imported reports. Do not assume the
    // separately evaluated target lies on the sweep.
    fn check(&self, f: f64, z0: f64) -> Result<(), String> {
        let b = Self::from_gamma(f, self.gamma(), z0)?;
        if (self.mhz - f).abs() > 1e-9
            || [
                (self.s11_db, b.s11_db),
                (self.r_ohm, b.r_ohm),
                (self.x_ohm, b.x_ohm),
                (self.vswr, b.vswr),
            ]
            .iter()
            .any(|(x, y)| (x - y).abs() > 1e-8 * (1. + y.abs()))
        {
            return Err("板端报告的频率、反射系数与阻抗不一致".into());
        }
        Ok(())
    }
}

pub(super) struct Sweep {
    pub samples: Vec<Point>,
    pub target: Point,
    pub feed_planes: Option<FeedPlanes>,
    pub min_s11_index: usize,
    pub touchstone: String,
}

impl Pcb {
    fn shift(&self, s: &Point, connector: bool) -> Result<Point, String> {
        let Some(c) = &self.coax else {
            return Ok(s.clone());
        };
        let gamma = if connector {
            c.embed(s.mhz, self.z0_ohm, s.gamma())?
        } else {
            c.residual(s.mhz, self.z0_ohm, s.gamma())?
        };
        Point::from_gamma(s.mhz, gamma, self.z0_ohm)
    }

    fn shift_all(&self, src: &[Point], connector: bool) -> Result<Vec<Point>, String> {
        src.iter().map(|s| self.shift(s, connector)).collect()
    }

    pub(super) fn sweep(
        &self,
        board_samples: Vec<Point>,
        board_target: Point,
    ) -> Result<Sweep, String> {
        let mut touchstone = String::from("! EMCraft PCB - Yee FDTD, top to reference plane\n");
        let (samples, target, feed_planes) = if let Some(c) = &self.coax {
            writeln!(
                touchstone,
                "! TEM coax {} mm, de-embedded {} mm from instrument, Zc {} ohm",
                c.length_mm,
                c.deembed_mm,
                c.zc_ohm()
            )
            .unwrap();
            let samples = self.shift_all(&board_samples, false)?;
            let target = self.shift(&board_target, false)?;
            let planes = FeedPlanes {
                zc_ohm: c.zc_ohm(),
                delay_ps: c.delay_ps(),
                connector_samples: self.shift_all(&board_samples, true)?,
                connector_target: self.shift(&board_target, true)?,
                board_samples,
                board_target,
            };
            (samples, target, Some(planes))
        } else {
            (board_samples, board_target, None)
        };
        writeln!(touchstone, "# MHz S RI R {}", self.z0_ohm).unwrap();
        for s in &samples {
            writeln!(
                touchstone,
                "{:.12} {:.14e} {:.14e}",
                s.mhz, s.s11_re, s.s11_im
            )
            .unwrap();
        }
        let min_s11_index = (0..samples.len())
            .min_by(|&a, &b| samples[a].s11_db.total_cmp(&samples[b].s11_db))
            .unwrap();
        Ok(Sweep {
            samples,
            target,
            feed_planes,
            min_s11_index,
            touchstone,
        })
    }

    fn decode_samples(&self, v: &Value) -> Result<Vec<Point>, String> {
        if v.as_array().map(Vec::len) != Some(self.points) {
            return Err("板端复数报告缺少扫频数据或点数不一致".into());
        }
        let samples = Vec::<Point>::deserialize(v).map_err(|e| e.to_string())?;
        for (i, s) in samples.iter().enumerate() {
            s.check(
                self.start_mhz
                    + (self.stop_mhz - self.start_mhz) * i as f64 / (self.points - 1) as f64,
                self.z0_ohm,
            )?;
        }
        Ok(samples)
    }

    /// None denotes a cache miss. Invalid or incomplete matching reports are
    /// errors, never substitutes for a new field solution.
    pub fn replane(&self, mut report: Value) -> Result<Option<Value>, String> {
        self.validate()?;
        if report["solver"] != "yee-fdtd-metal-cpml" {
            return Ok(None);
        }
        let mut old = Pcb::deserialize(&report["project"]).map_err(|e| e.to_string())?;
        old.validate()?;
        let had_line = old.coax.is_some();
        let changed_line = old.coax != self.coax;
        old.coax = self.coax.clone();
        old.name.clone_from(&self.name);
        if old != *self {
            return Ok(None);
        }
        if had_line != report["feed_planes"].is_object() {
            return Err("报告缺少独立的板端复数解或参考面不一致".into());
        }
        let (samples, target) = if had_line {
            let f = &report["feed_planes"];
            (&f["board_samples"], &f["board_target"])
        } else {
            (&report["samples"], &report["target"])
        };
        let samples = self.decode_samples(samples)?;
        let target = Point::deserialize(target).map_err(|e| e.to_string())?;
        target.check(self.target_mhz, self.z0_ohm)?;
        let sweep = self.sweep(samples, target)?;
        report["project"] = json!(self);
        report["samples"] = json!(sweep.samples);
        report["target"] = json!(sweep.target);
        report["touchstone"] = sweep.touchstone.into();
        report["min_s11_index"] = sweep.min_s11_index.into();
        report["postprocess_version"] = env!("CARGO_PKG_VERSION").into();
        let obj = report.as_object_mut().unwrap();
        obj.remove("feed_planes");
        if changed_line {
            obj.remove("assessment");
        }
        if let Some(planes) = sweep.feed_planes {
            obj.insert("feed_planes".into(), json!(planes));
        }
        if self
            .coax
            .as_ref()
            .is_some_and(|c| c.length_mm != c.deembed_mm)
        {
            obj.remove("measured");
        }
        // Both grids must be compared at the newly selected plane. Preserve
        // the original coarse board samples for subsequent plane changes.
        if let Some(c) = obj.remove("convergence") {
            let board = self.decode_samples(
                &c[if had_line {
                    "coarse_board_samples"
                } else {
                    "coarse_samples"
                }],
            )?;
            let mut coarse = json!({"project":self, "solver":report["solver"],"version":report["version"],
                "samples":self.shift_all(&board,false)?,
                "converged":c["coarse_converged"].as_bool().unwrap_or(c["coarse_tail_db"].as_f64().is_some_and(|v|v< -40.))});
            coarse["project"]["mesh"] = c["coarse_mesh"].clone();
            for k in [
                "grid",
                "steps",
                "tail_db",
                "min_cell_mm",
                "discretization",
                "geometry",
                "elapsed_s",
            ] {
                coarse[k] = c[format!("coarse_{k}")].clone();
            }
            if self.coax.is_some() {
                coarse["feed_planes"] = json!({"board_samples":board});
            }
            report = convergence::compare_pair(&coarse, report, c["adaptive"] == true)?;
        }
        if changed_line && self.precision.is_some() {
            crate::assessment::attach(&mut report)?;
        }
        Ok(Some(report))
    }
}
