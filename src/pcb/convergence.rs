//! Compare adjacent spatial resolutions on the same PCB and frequency grid.
//! Measured data is deliberately excluded from the inputs to this check.
use super::{Mesh, Pcb};
use serde::Deserialize;
use serde_json::{Value, json};

const LIMIT_DB: f64 = 0.5;
const TAIL_DB: f64 = -40.;

fn previous(mesh: Mesh) -> Result<Mesh, String> {
    match mesh {
        Mesh::Ultra => Ok(Mesh::Fine),
        Mesh::Fine => Ok(Mesh::Standard),
        Mesh::Standard => Ok(Mesh::Preview),
        Mesh::Preview => Err("网格收敛检查需要选择标准、精细或超精细网格".into()),
    }
}

impl Pcb {
    pub fn converge(&self) -> Result<Value, String> {
        let mut coarse = self.clone();
        coarse.mesh = previous(self.mesh)?;
        // Check both memory and time-step budgets before starting the GPU.
        coarse.plan()?;
        self.plan()?;
        let first = serde_json::to_value(coarse.solve_segment(1)?).map_err(|e| e.to_string())?;
        let second = serde_json::to_value(self.solve_segment(2)?).map_err(|e| e.to_string())?;
        compare(&first, second)
    }
}

#[derive(Deserialize)]
struct Sample {
    mhz: f64,
    s11_db: f64,
    s11_re: Option<f64>,
    s11_im: Option<f64>,
}

#[derive(Deserialize)]
struct Sweep {
    project: Pcb,
    solver: String,
    version: String,
    grid: [u32; 3],
    steps: usize,
    tail_db: f64,
    converged: bool,
    samples: Vec<Sample>,
}

impl Sweep {
    fn read(report: &Value) -> Result<Self, String> {
        let sweep = Self::deserialize(report).map_err(|e| format!("PCB 求解报告格式有误，{e}"))?;
        let p = &sweep.project;
        p.validate()?;
        if sweep.grid.contains(&0) || sweep.steps == 0 || sweep.samples.len() != p.points {
            return Err("求解报告的网格、步数或扫频点数无效".into());
        }
        for (i, s) in sweep.samples.iter().enumerate() {
            let f = p.start_mhz + (p.stop_mhz - p.start_mhz) * i as f64 / (p.points - 1) as f64;
            if !s.mhz.is_finite() || (s.mhz - f).abs() > 1e-9 || !s.s11_db.is_finite() {
                return Err("求解报告与工程的扫频设置不一致或采样数据无效".into());
            }
        }
        // Older archived reports did not carry these diagnostics. Do not let a
        // truncated current report accidentally pass by falling back to them.
        if sweep.solver == "yee-fdtd-metal-cpml"
            && sweep.version == env!("CARGO_PKG_VERSION")
            && (report["geometry"]["pass"].as_bool().is_none()
                || sweep
                    .samples
                    .iter()
                    .any(|p| p.s11_re.is_none() || p.s11_im.is_none()))
        {
            return Err("网格比较缺少几何检查或完整复数反射系数".into());
        }
        Ok(sweep)
    }

    fn minimum(&self) -> (f64, bool) {
        let samples = &self.samples;
        // read() verifies that there are at least three points. An equal
        // minimum at either endpoint also leaves the dip unresolved.
        let low = samples
            .iter()
            .min_by(|a, b| a.s11_db.total_cmp(&b.s11_db))
            .unwrap();
        (
            low.mhz,
            samples[0].s11_db > low.s11_db && samples[samples.len() - 1].s11_db > low.s11_db,
        )
    }
}

/// Return the complete finer report with its mesh comparison attached.
/// This can also be used for two independent, previously saved runs.
pub fn compare(coarse: &Value, fine: Value) -> Result<Value, String> {
    let mut result = compare_pair(coarse, fine, false)?;
    if result["project"]["precision"].is_object() {
        crate::assessment::attach(&mut result)?;
    } else if let Some(obj) = result.as_object_mut() {
        obj.remove("assessment");
    }
    Ok(result)
}

pub(super) fn compare_pair(
    coarse: &Value,
    mut fine: Value,
    adaptive: bool,
) -> Result<Value, String> {
    let mut a = Sweep::read(coarse)?;
    let b = Sweep::read(&fine)?;
    if a.solver != b.solver || a.version != b.version {
        return Err("两份报告须使用同一求解器及版本".into());
    }
    if adaptive {
        if a.project.mesh != b.project.mesh
            || a.project.precision.is_none()
            || a.grid == b.grid
            || a.grid.iter().zip(b.grid).any(|(x, y)| *x > y)
        {
            return Err("自适应检查需要同一基础档和真实加密后的网格".into());
        }
    } else if previous(b.project.mesh)? != a.project.mesh {
        return Err("请按由粗到细的顺序提供相邻两档网格的报告".into());
    }
    a.project.mesh = b.project.mesh;
    if a.project != b.project {
        return Err("两份报告的 PCB 工程参数不一致".into());
    }
    let (coarse_min, a_interior) = a.minimum();
    let (fine_min, b_interior) = b.minimum();
    let delta_mhz = fine_min - coarse_min;
    let p = &b.project;
    let spacing = (p.stop_mhz - p.start_mhz) / (p.points - 1) as f64;
    let limit_mhz = spacing.max(0.005 * (p.start_mhz + p.stop_mhz) / 2.);
    let mut max_delta_db = 0_f64;
    let mut sum = 0.;
    let mut max_complex_delta = 0f64;
    let mut complex_count = 0;
    for (x, y) in a.samples.iter().zip(&b.samples) {
        let diff = (y.s11_db - x.s11_db).abs();
        max_delta_db = max_delta_db.max(diff);
        sum += diff;
        if let (Some(re), Some(im), Some(br), Some(bi)) = (x.s11_re, x.s11_im, y.s11_re, y.s11_im) {
            max_complex_delta = max_complex_delta.max((re - br).hypot(im - bi));
            complex_count += 1;
        }
    }
    let has_complex = complex_count == p.points;
    let reports = [coarse, &fine];
    let legacy = reports.iter().all(|r| {
        r["geometry"].is_null()
            && super::Geometry::counts_clear(&r["geometry"], &r["discretization"])
    });
    let geometry_ok = (!legacy).then(|| {
        reports
            .iter()
            .all(|r| super::Geometry::passed(&r["geometry"], &r["discretization"]))
    });
    let limit_complex = p.precision.as_ref().map_or(0.05, |v| v.delta_s);
    let phase_ok = !has_complex || max_complex_delta <= limit_complex;
    let temporal_ok = a.converged && b.converged && a.tail_db < TAIL_DB && b.tail_db < TAIL_DB;
    let interior = a_interior && b_interior;
    let spatial_ok = phase_ok
        && geometry_ok != Some(false)
        && interior
        && delta_mhz.abs() <= limit_mhz + 1e-9
        && max_delta_db <= LIMIT_DB;
    fine["convergence"] = json!({
        "geometry_ok":geometry_ok, "coarse_geometry": coarse["geometry"],
        "max_complex_delta":has_complex.then_some(max_complex_delta),"limit_complex":limit_complex, "adaptive":adaptive,
        "coarse_mesh": coarse["project"]["mesh"], "fine_mesh": p.mesh,
        "coarse_samples": coarse["samples"], "coarse_converged": a.converged,
        "coarse_min_mhz": coarse_min, "fine_min_mhz": fine_min,
        "delta_mhz": delta_mhz, "max_delta_db": max_delta_db, "mae_db": sum / p.points as f64,
        "temporal_ok": temporal_ok, "spatial_ok": spatial_ok, "interior_minima": interior,
        "limit_db": LIMIT_DB, "limit_mhz": limit_mhz, "passed": temporal_ok && spatial_ok,
        "coarse_min_cell_mm": coarse["min_cell_mm"],
        "coarse_grid": a.grid, "coarse_steps": a.steps, "coarse_tail_db": a.tail_db,
        "coarse_elapsed_s": coarse["elapsed_s"], "coarse_discretization": coarse["discretization"],
    });
    if p.coax.is_some() {
        let board = &coarse["feed_planes"]["board_samples"];
        if board.as_array().map(Vec::len) != Some(p.points) {
            return Err("粗网格缺少同轴去嵌前的板端解".into());
        }
        fine["convergence"]["coarse_board_samples"] = board.clone();
        if adaptive {
            let board_view = |data: &Value| {
                let mut obs = json!({});
                for k in [
                    "project",
                    "solver",
                    "version",
                    "grid",
                    "steps",
                    "tail_db",
                    "converged",
                    "geometry",
                    "discretization",
                ] {
                    obs[k] = data[k].clone();
                }
                obs["samples"] = data["feed_planes"]["board_samples"].clone();
                obs["project"].as_object_mut().unwrap().remove("coax");
                obs
            };
            let both = compare_pair(&board_view(coarse), board_view(&fine), true)?;
            let checks = &both["convergence"];
            fine["convergence"]["board"] = json!({
                "max_complex_delta":checks["max_complex_delta"],"max_delta_db":checks["max_delta_db"],
                "delta_mhz":checks["delta_mhz"],"passed":checks["passed"]});
        }
    }
    Ok(fine)
}
