//! User controls for the field-driven refinement loop. Nothing in these
//! settings depends on an external reference or a particular board.
use super::Pcb;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Precision {
    pub conformal: bool,
    pub coupled_port: bool,
    pub passes: usize,
    pub refine_pct: f64,
    pub delta_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band_mhz: Option<[f64; 2]>,
}

impl Default for Precision {
    fn default() -> Self {
        Self {
            conformal: true,
            coupled_port: true,
            passes: 3,
            refine_pct: 6.,
            delta_s: 0.02,
            band_mhz: None,
        }
    }
}

impl Precision {
    pub(super) fn validate(&self, p: &Pcb) -> Result<(), String> {
        if !(2..=6).contains(&self.passes)
            || !(1.0..=20.).contains(&self.refine_pct)
            || !(0.001..=0.1).contains(&self.delta_s)
        {
            return Err("自适应求解需要 2–6 轮、每轴加密预算 1–20%、复数 ΔS 目标 0.001–0.1".into());
        }
        if let Some([a, b]) = self.band_mhz {
            let count = (0..p.points)
                .filter(|i| {
                    let f = p.start_mhz
                        + *i as f64 * (p.stop_mhz - p.start_mhz) / (p.points - 1) as f64;
                    f >= a - 1e-9 && f <= b + 1e-9
                })
                .count();
            if !(p.start_mhz..p.stop_mhz).contains(&a)
                || !(a..=p.stop_mhz).contains(&b)
                || count < 3
            {
                return Err("工作频段须位于扫频范围内且覆盖至少三个采样频点".into());
            }
        }
        Ok(())
    }
}

use super::{Grid, convergence, mesh::Repair};
use serde_json::{Value, json};
use std::path::Path;

type Lines = [Vec<f64>; 3];

impl Grid {
    fn port_span(&self) -> [(usize, usize); 2] {
        let i = (self.cfg.port_xy % self.cfg.nx) as usize;
        let j = (self.cfg.port_xy / self.cfg.nx) as usize;
        [(i, i + self.ports.len() - 1), (j, j)]
    }

    // The finite drive has a physical cross section even for a one-edge
    // source. Splitting an adjacent cell changes its parasitic inductance.
    pub(super) fn at_drive(&self, d: usize, cell: usize) -> bool {
        d < 2 && {
            let (a, b) = self.port_span()[d];
            cell + 1 >= a && cell <= b
        }
    }

    fn drive_support(&self) -> [Vec<f64>; 2] {
        let bounds = self.port_span();
        std::array::from_fn(|d| {
            let (a, b) = bounds[d];
            self.axes[d][a - 1..=b + 1].to_vec()
        })
    }
}

// A change to a bad rasterization can make the field indicator look
// benign. Reserve in-plane budget for topology first, then use the
// remaining slots and independent through-stack marks for field error.
fn next_grid(
    p: &Pcb,
    repair: &Repair,
    drive: &[Vec<f64>; 2],
    prior: &Lines,
    fields: &Lines,
) -> Result<(Grid, Lines), String> {
    let guided = !repair.before.clear();
    if guided && repair.proposed_mm.iter().all(Vec::is_empty) {
        let mut causes = vec![];
        if repair.protected_cells != [0; 2] {
            causes.push("馈电横截面受保护");
        }
        if repair.pitch_limited_cells != [0; 2] {
            causes.push("达到最小插线间距");
        }
        if repair.truncated_evidence {
            causes.push("定位记录已截断");
        }
        if causes.is_empty() {
            causes.push("没有可细分的几何位置");
        }
        return Err(causes.join("、"));
    }
    let mut cause = String::from("没有可加密的场区间");
    let combined;
    let candidates: [&[f64]; 3] = if guided {
        combined = repair.combine(fields);
        [&combined[0], &combined[1], &fields[2]]
    } else {
        [&fields[0], &fields[1], &fields[2]]
    };
    let mut trials = Vec::new();
    for split in [1, 2, 4, 8, 16, 32, 64, 128, 256] {
        let [x, y, z] = candidates.map(|v| v.len().div_ceil(split));
        let mut attempts = vec![[x, y, z], [x, y, 0]];
        if guided {
            // If field marks interfere, try the pure repair and then each
            // damaged axis alone. Never settle for just a field refinement.
            let [a, b] = repair
                .proposed_mm
                .each_ref()
                .map(|v| v.len().div_ceil(split));
            attempts.extend([[a, b, z], [a, b, 0], [a, 0, 0], [0, b, 0]]);
        }
        for n in attempts {
            if n == [0; 3] || trials.contains(&n) {
                continue;
            }
            trials.push(n);
            let mut next = prior.clone();
            for d in 0..3 {
                next[d].extend_from_slice(&candidates[d][..n[d]]);
                next[d].sort_by(f64::total_cmp);
            }
            let g = match Grid::refined(p, &next) {
                Ok(g) => g,
                Err(e) => {
                    cause = e;
                    continue;
                }
            };
            if g.axes.each_ref().map(Vec::len) == repair.grid {
                cause = "未产生新的网格线".to_string();
                continue;
            }
            if &g.drive_support() != drive {
                cause = "新增网格会改变馈电横截面".to_string();
                continue;
            }
            if g.risks().worsens(repair.before) {
                cause = "新增网格使铜区缺失、共享、断裂、未解析间隙或过孔退化增加".to_string();
                continue;
            }
            return Ok((g, next));
        }
    }
    Err(cause)
}

// A small late-time port voltage alone can miss stored energy. On a
// resolved board, repeat only if a longer record can still be obtained.
// Both attempts use the same material coefficients, geometry and pulse.
fn needs_longer_window(r: &super::Report) -> bool {
    r.geometry.pass
        && r.observation
            .as_ref()
            .is_some_and(|q| r.steps < q.limit_steps)
        && r.fields
            .as_ref()
            .and_then(|f| f.balance.as_ref())
            .is_some_and(|b| b.residual_pct > 1.)
}

impl Pcb {
    pub fn adaptive(&self, archive: Option<&Path>) -> Result<Value, String> {
        let mut p = self.clone();
        let settings = p.precision.get_or_insert_with(Precision::default).clone();
        p.validate()?;
        let mut lines: Lines = Default::default();
        let mut passes = Vec::new();
        let mut previous: Option<Value> = None;
        let mut grid = Grid::new(&p)?;
        let drive_support = grid.drive_support();
        if let Some(dir) = archive {
            std::fs::create_dir(dir).map_err(|e| format!("请指定尚不存在的记录目录，{e}"))?;
        }
        let mut added = [0usize; 3];
        for pass in 1..=settings.passes {
            if drive_support != grid.drive_support() {
                return Err("加密后馈电横截面变动，不能比较物理条件不同的两轮解".into());
            }
            eprintln!("EMCRAFT_ADAPTIVE {pass} {}", settings.passes);
            let repair = grid.repair_plan(&p, settings.refine_pct);
            let mut r = p.solve_grid(grid, 0, true, true)?;
            let retry = if needs_longer_window(&r) {
                let initial = json!({"steps":r.steps,"tail_db":r.tail_db,"elapsed_s":r.elapsed_s,
                    "power_error_pct":r.fields.as_ref().unwrap().balance.as_ref().unwrap().residual_pct,
                    "target":r.target});
                if let Some(dir) = archive {
                    let path = dir.join(format!("short-{pass}.json"));
                    let out = std::fs::File::create_new(path).map_err(|e| e.to_string())?;
                    let mut w = std::io::BufWriter::new(out);
                    serde_json::to_writer(&mut w, &r).map_err(|e| e.to_string())?;
                    std::io::Write::flush(&mut w).map_err(|e| e.to_string())?;
                }
                let mut longer = Grid::refined(&p, &lines)?;
                longer.cfg.min_steps = u32::MAX;
                eprintln!("EMCRAFT_RECHECK {pass} {}", settings.passes);
                let mut next = p.solve_grid(longer, 0, true, true)?;
                if next.grid != r.grid
                    || next.step_ps != r.step_ps
                    || next.steps != r.observation.as_ref().unwrap().limit_steps
                {
                    return Err("功率复核的网格或时窗不一致".into());
                }
                next.elapsed_s += r.elapsed_s;
                r = next;
                Some(initial)
            } else {
                None
            };
            let candidates = std::mem::take(&mut r.fields.as_mut().unwrap().candidates);
            let mut data = serde_json::to_value(r).map_err(|e| e.to_string())?;
            if let Some(last) = previous.take() {
                data = convergence::compare_pair(&last, data, true)?;
            }
            let c = if p.coax.is_some() {
                &data["convergence"]["board"]
            } else {
                &data["convergence"]
            };
            let (samples, target) = if p.coax.is_some() {
                (
                    &data["feed_planes"]["board_samples"],
                    &data["feed_planes"]["board_target"],
                )
            } else {
                (&data["samples"], &data["target"])
            };
            let low = samples
                .as_array()
                .unwrap()
                .iter()
                .min_by(|a, b| {
                    a["s11_db"]
                        .as_f64()
                        .unwrap()
                        .total_cmp(&b["s11_db"].as_f64().unwrap())
                })
                .unwrap();
            let converged = c["passed"] == true;
            passes.push(json!({"pass":pass,"grid":data["grid"],"steps":data["steps"],"elapsed_s":data["elapsed_s"],
                "added":added,"tail_db":data["tail_db"],"min_mhz":low["mhz"],
                "max_delta_s":c["max_complex_delta"],"max_delta_db":c["max_delta_db"],"delta_mhz":c["delta_mhz"],
                "geometry_ok":data["geometry"]["pass"],"converged":converged,"temporal_ok":data["converged"],
                "target":target,"power_error_pct":data["fields"]["balance"]["residual_pct"]}));
            if let Some(short) = retry {
                passes.last_mut().unwrap()["short_window"] = short;
            }
            let mut next = None;
            let reason = if data["converged"] != true {
                "延长时窗后端口仍未充分衰减".to_string()
            } else if converged {
                "相邻两轮已通过复数反射、幅度、谷值频差、几何和时域检查".to_string()
            } else if pass == settings.passes {
                "已达到迭代上限，网格检查尚未通过".to_string()
            } else {
                match next_grid(&p, &repair, &drive_support, &lines, &candidates) {
                    Ok(v) => {
                        next = Some(v);
                        "已生成下一轮局部网格".to_string()
                    }
                    Err(e) => format!("加密停止，{e}"),
                }
            };
            if !repair.before.clear() {
                let last = passes.last_mut().unwrap();
                last["geometry_refinement"] = json!(repair);
                if let Some((g, new_lines)) = &next {
                    last["geometry_refinement"]["after"] = json!(g.risks());
                    last["geometry_refinement"]["accepted_mm"] = json!([0, 1].map(|d| {
                        new_lines[d]
                            .iter()
                            .filter(|a| lines[d].binary_search_by(|b| b.total_cmp(a)).is_err())
                            .collect::<Vec<_>>()
                    }));
                } else {
                    last["geometry_refinement"]["stopped"] = json!(reason);
                }
            }
            data["adaptive"] = json!({"passes":passes,"stop_reason":reason,"converged":converged,
                "delta_s_limit":settings.delta_s,"extra_mm":lines, "drive_support_mm":drive_support});
            crate::assessment::attach(&mut data)?;
            if let Some(dir) = archive {
                let path = dir.join(format!("pass-{pass}.json"));
                let out = std::fs::File::create_new(path).map_err(|e| e.to_string())?;
                let mut w = std::io::BufWriter::new(out);
                serde_json::to_writer(&mut w, &data).map_err(|e| e.to_string())?;
                std::io::Write::flush(&mut w).map_err(|e| e.to_string())?;
            }
            let Some((new_grid, new_lines)) = next else {
                return Ok(data);
            };
            added = std::array::from_fn(|d| new_lines[d].len() - lines[d].len());
            lines = new_lines;
            grid = new_grid;
            // Retain only the data required by the adjacent-pass comparison.
            let obj = data.as_object_mut().unwrap();
            for key in ["fields", "rf", "adaptive", "convergence", "touchstone"] {
                obj.remove(key);
            }
            previous = Some(data);
        }
        unreachable!()
    }
}

/// Controlled time-window diagnostic. Rebuild a saved grid, disable only
/// early termination and replay it through the full extended observation.
/// No reference or prior field solution enters the propagation.
#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "requires archived grid and explicit output paths"]
fn replay_full_observation() {
    use std::{env, fs};
    let src = env::var("EMCRAFT_SAVED_GRID").expect("EMCRAFT_SAVED_GRID");
    let dst = env::var("EMCRAFT_WINDOW_RESULT").expect("EMCRAFT_WINDOW_RESULT");
    let r: Value = serde_json::from_slice(&fs::read(src).unwrap()).unwrap();
    let p = Pcb::deserialize(&r["project"]).unwrap();
    let lines = Lines::deserialize(&r["adaptive"]["extra_mm"]).unwrap();
    let mut g = Grid::refined(&p, &lines).unwrap();
    assert_eq!(json!(g.drive_support()), r["adaptive"]["drive_support_mm"]);
    // min_steps is read only by the host's early-termination test.
    g.cfg.min_steps = u32::MAX;
    let report = p.solve_grid(g, 0, true, true).unwrap();
    let mut full = json!(report);
    assert_eq!(full["grid"], r["grid"]);
    assert_eq!(full["step_ps"], r["step_ps"]);
    assert_eq!(full["steps"], r["observation"]["limit_steps"]);
    full["replay"] = json!({"extra_mm":lines,"original_steps":r["steps"]});
    let output = fs::File::create_new(dst).unwrap();
    serde_json::to_writer(output, &full).unwrap();
}

#[cfg(test)]
mod tests;
