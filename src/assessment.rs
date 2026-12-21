//! A posteriori assessment. Reference data never enters the time stepper,
//! mesh selection, excitation or material coefficients.
use crate::pcb::{self, Pcb};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::f64::consts::PI;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    format: String,
    kind: String,
    name: String,
    z0_ohm: f64,
    plane: String,
    #[serde(default)]
    conditions_matched: bool,
    #[serde(default)]
    same_mode: bool,
    #[serde(default)]
    samples: Vec<Reading>,
    radiation: Option<Radiation>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Radiation {
    mhz: f64,
    peak_gain_dbi: Option<f64>,
    efficiency_pct: Option<f64>,
    pattern: Option<Angular>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Angular {
    theta_deg: Vec<f64>,
    phi_deg: Vec<f64>,
    normalized_power: Vec<f64>,
}
#[derive(Debug, Deserialize)]
struct Reading {
    mhz: f64,
    s11_db: f64,
    s11_re: Option<f64>,
    s11_im: Option<f64>,
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}
fn decode<T: serde::de::DeserializeOwned>(v: &Value) -> Result<T, String> {
    T::deserialize(v).map_err(|e| format!("报告数据无效，{e}"))
}
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-7
}
impl Reading {
    fn gamma(&self) -> Result<[f64; 2], String> {
        match (self.s11_re, self.s11_im) {
            (Some(x), Some(y))
                if x.hypot(y) <= 1. && close(self.s11_db, 20. * x.hypot(y).max(1e-15).log10()) =>
            {
                Ok([x, y])
            }
            _ => Err("反射系数复数与幅度不一致".into()),
        }
    }
}

impl Reference {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| "对照文件需要 UTF-8")?
            .trim_start_matches('\u{feff}')
            .trim();
        let r: Self = if text.starts_with('{') {
            serde_json::from_str(text).map_err(|e| format!("对照文件格式有误，{e}"))?
        } else {
            let (z, rows) = pcb::rf::parse_s1p(text)?;
            Self {
                format: "emcraft-reference/1".into(),
                kind: "measurement".into(),
                name: "Touchstone 板端测量".into(),
                plane: "board".into(),
                z0_ohm: z,
                conditions_matched: false,
                same_mode: false,
                radiation: None,
                samples: rows
                    .into_iter()
                    .map(|(f, g)| Reading {
                        mhz: f,
                        s11_db: 20. * g.norm().max(1e-15).log10(),
                        s11_re: Some(g.re),
                        s11_im: Some(g.im),
                    })
                    .collect(),
            }
        };
        if r.format != "emcraft-reference/1"
            || !matches!(r.kind.as_str(), "measurement" | "published" | "simulation")
            || r.name.trim().is_empty()
            || r.name.chars().count() > 200
            || r.name.chars().any(char::is_control)
            || r.plane != "board"
            || r.z0_ohm <= 0.
        {
            return Err("需要具名的板端实测、公开数据或仿真参考，格式 emcraft-reference/1".into());
        }
        if r.samples.is_empty() && r.radiation.is_none() {
            return Err("缺少对照样本".into());
        }
        if !r.samples.is_empty()
            && (r.samples.len() < 3
                || r.samples.windows(2).any(|a| a[0].mhz >= a[1].mhz)
                || r.samples.iter().any(|v| v.mhz <= 0. || v.s11_db > 0.))
        {
            return Err("反射参考须按正频率递增，至少三点且为无源幅度".into());
        }
        for s in &r.samples {
            if s.s11_re.is_some() || s.s11_im.is_some() {
                s.gamma()?;
            }
        }
        if let Some(f) = &r.radiation
            && (f.mhz <= 0.
                || f.efficiency_pct.is_some_and(|x| !(0.0..=100.).contains(&x))
                || (f.peak_gain_dbi.is_none() && f.efficiency_pct.is_none() && f.pattern.is_none()))
        {
            return Err("辐射参考的频率、效率或观测量无效".into());
        }
        Ok(r)
    }
}

fn dip(data: &[Reading]) -> Option<(f64, usize)> {
    let d = data.iter().min_by(|a, b| a.s11_db.total_cmp(&b.s11_db))?;
    if d.s11_db >= data.first()?.s11_db || d.s11_db >= data.last()?.s11_db {
        return None;
    }
    let n = data
        .windows(3)
        .filter(|w| w[1].s11_db < w[0].s11_db && w[1].s11_db <= w[2].s11_db)
        .count();
    (n > 0).then_some((d.mhz, n))
}
fn check_grid(rows: &[Reading], q: &Settings) -> Result<(), String> {
    if rows.len() != q.count || q.count < 3 {
        return Err("频点数不一致".into());
    }
    for (i, r) in rows.iter().enumerate() {
        if !close(
            r.mhz,
            q.lo + (q.hi - q.lo) * i as f64 / (q.count - 1) as f64,
        ) {
            return Err("频率轴与模型不一致".into());
        }
        r.gamma()?;
    }
    Ok(())
}

// Interpolate only within data coverage. Complex curves are interpolated
// in Cartesian coordinates, digitized plots on their original dB ordinate.
fn at(rows: &[Reading], mhz: f64) -> Option<f64> {
    let i = rows.partition_point(|p| p.mhz < mhz - 1e-8);
    let b = rows.get(i)?;
    if close(b.mhz, mhz) {
        return Some(b.s11_db);
    }
    let a = rows.get(i.checked_sub(1)?)?;
    let t = (mhz - a.mhz) / (b.mhz - a.mhz);
    let interp = |x: f64, y: f64| x + (y - x) * t;
    match (a.s11_re, a.s11_im, b.s11_re, b.s11_im) {
        (Some(x), Some(y), Some(u), Some(v)) => {
            Some(20. * interp(x, u).hypot(interp(y, v)).max(1e-15).log10())
        }
        _ => Some(interp(a.s11_db, b.s11_db)),
    }
}

struct Settings {
    lo: f64,
    hi: f64,
    count: usize,
    target: f64,
    z0: f64,
    band: [f64; 2],
    wire: bool,
}
fn settings(data: &Value) -> Result<Settings, String> {
    let p = &data["project"];
    match data["solver"].as_str() {
        Some("yee-fdtd-metal-cpml") => {
            let p: Pcb = decode(p)?;
            p.validate()?;
            let band = p
                .precision
                .as_ref()
                .and_then(|q| q.band_mhz)
                .unwrap_or([p.start_mhz, p.stop_mhz]);
            Ok(Settings {
                lo: p.start_mhz,
                hi: p.stop_mhz,
                count: p.points,
                target: p.target_mhz,
                z0: p.z0_ohm,
                band,
                wire: false,
            })
        }
        Some("thin-wire-efie-galerkin") => {
            let p: crate::Project = decode(p)?;
            p.validate()?;
            Ok(Settings {
                lo: p.start_mhz,
                hi: p.stop_mhz,
                count: p.points,
                target: p.target_mhz,
                z0: p.z0_ohm,
                band: [p.start_mhz, p.stop_mhz],
                wire: true,
            })
        }
        _ => Err("缺少受支持的求解器标识".into()),
    }
}

// Always test the original board plane. An optional lossy connector can
// obscure a large difference, or magnify a small one near a matching null.
fn grid_delta(data: &Value, q: &Settings, fine: &[Reading]) -> Result<(Option<f64>, bool), String> {
    let mut complete = true;
    let c = &data["convergence"];
    let coarse: Vec<[f64; 2]> = if q.wire {
        if data["coarse_gamma"].is_null() {
            return Ok((None, false));
        }
        let a: Vec<[f64; 2]> = decode(&data["coarse_gamma"])?;
        let n: usize = decode(&data["segments"])?;
        let old: usize = decode(&data["coarser_segments"])?;
        if old == 0 || old >= n || a.len() != fine.len() || a.iter().any(|v| v[0].hypot(v[1]) >= 1.)
        {
            return Err("粗分段复数样本异常".into());
        }
        a
    } else {
        if c.is_null() {
            return Ok((None, false));
        }
        let rows: Vec<Reading> = decode(
            &c[if data["project"]["coax"].is_object() {
                "coarse_board_samples"
            } else {
                "coarse_samples"
            }],
        )?;
        check_grid(&rows, q)?;
        let a: [usize; 3] = decode(&c["coarse_grid"])?;
        let b: [usize; 3] = decode(&data["grid"])?;
        if a.contains(&0)
            || b.contains(&0)
            || a == b
            || (c["adaptive"] == true && a.iter().zip(b).any(|(x, y)| *x > y))
        {
            return Err("缺少两个不同的真实网格".into());
        }
        let tolerance = ((q.hi - q.lo) / (q.count - 1) as f64).max(0.005 * (q.lo + q.hi) * 0.5);
        let interior = dip(&rows)
            .zip(dip(fine))
            .is_some_and(|((x, _), (y, _))| (x - y).abs() <= tolerance + 1e-9);
        complete = interior
            && pcb::Geometry::passed(&c["coarse_geometry"], &c["coarse_discretization"])
            && c["coarse_converged"] == true
            && number(&c["coarse_tail_db"]).is_some_and(|t| t < -40.)
            && rows
                .iter()
                .zip(fine)
                .all(|(x, y)| (x.s11_db - y.s11_db).abs() <= 0.5);
        rows.iter()
            .map(Reading::gamma)
            .collect::<Result<Vec<_>, _>>()?
    };
    let mut delta = 0f64;
    for (r, [re, im]) in fine.iter().zip(coarse) {
        let [x, y] = r.gamma()?;
        delta = delta.max((x - re).hypot(y - im));
    }
    let limit = number(&data["project"]["precision"]["delta_s"]).unwrap_or(0.02);
    Ok((Some(delta), complete && delta <= limit))
}

fn pattern(data: &Value, q: &Settings, refp: &Angular) -> Result<f64, String> {
    let f = &data["fields"];
    let (theta, phi, power): (Vec<f64>, Vec<f64>, Vec<f64>) = if q.wire {
        (
            (0..=180).map(|i| i as f64).collect(),
            vec![0.],
            decode(&data["target"]["normalized_power"])?,
        )
    } else {
        let db: Vec<f64> = decode(&f["directivity_dbi"])?;
        let peak = db.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (
            decode(&f["theta_deg"])?,
            decode(&f["phi_deg"])?,
            db.iter().map(|x| 10f64.powf((x - peak) / 10.)).collect(),
        )
    };
    if theta.len() < 3
        || phi.is_empty()
        || theta != refp.theta_deg
        || phi != refp.phi_deg
        || power.len() != theta.len() * phi.len()
        || refp.normalized_power.len() != power.len()
        || !close(theta[0], 0.)
        || !close(*theta.last().unwrap(), 180.)
        || theta.windows(2).any(|t| t[0] >= t[1])
        || phi
            .iter()
            .enumerate()
            .any(|(i, x)| !close(*x, 360. * i as f64 / phi.len() as f64))
        || refp
            .normalized_power
            .iter()
            .chain(&power)
            .any(|x| !(0.0..=1.00001).contains(x))
        || refp.normalized_power.iter().copied().fold(0., f64::max) < 0.99999
    {
        return Err("方向图须使用相同角度网格、归一化线性功率和完整球面".into());
    }
    let mut error = 0.;
    for (i, t) in theta.iter().enumerate() {
        let lo = if i == 0 {
            0.
        } else {
            (t + theta[i - 1]).to_radians() * 0.5
        };
        let hi = if i + 1 == theta.len() {
            PI
        } else {
            (t + theta[i + 1]).to_radians() * 0.5
        };
        for j in 0..phi.len() {
            let k = i * phi.len() + j;
            error += (lo.cos() - hi.cos()) * (power[k] - refp.normalized_power[k]).powi(2);
        }
    }
    Ok(100. * (error / (2. * phi.len() as f64)).sqrt())
}

#[derive(Serialize)]
struct Metric {
    id: &'static str,
    label: &'static str,
    unit: &'static str,
    limit: f64,
    value: Option<f64>,
    status: &'static str,
    detail: String,
}
fn metric(
    id: &'static str,
    label: &'static str,
    unit: &'static str,
    limit: f64,
    value: Option<f64>,
    detail: &str,
) -> Metric {
    let value = value.filter(|x| x.is_finite());
    let status = match value {
        Some(v) if v <= limit + 1e-10 => "pass",
        Some(_) => "fail",
        None => "unverified",
    };
    Metric {
        id,
        label,
        unit,
        limit,
        value,
        status,
        detail: detail.to_string(),
    }
}

// Rebuild the target reflection and accepted power using the stored complex
// voltage and current. A scalar residual alone cannot certify a port.
fn check_port(data: &Value, q: &Settings) -> Result<bool, String> {
    let rf = &data["rf"];
    if data["project"]["precision"]["coupled_port"] != true || rf.is_null() {
        return Ok(false);
    }
    let raw = if data["project"]["coax"].is_object() {
        &data["feed_planes"]
    } else {
        data
    };
    let (samples, target) = if data["project"]["coax"].is_object() {
        (&raw["board_samples"], &raw["board_target"])
    } else {
        (&raw["samples"], &raw["target"])
    };
    for key in [
        "voltage_v",
        "current_a",
        "board_samples",
        "board_target",
        "forward_w",
        "reflected_w",
        "accepted_w",
        "max_independent_s11_delta",
    ] {
        if rf[key].is_null() {
            return Ok(false);
        }
    }
    if rf["board_samples"] != *samples || rf["board_target"] != *target {
        return Err("板端数据与射频探针记录不一致".into());
    }
    let point: Reading = decode(target)?;
    let [x, y] = point.gamma()?;
    let [u, v]: [f64; 2] = decode(&rf["voltage_v"])?;
    let [i, j]: [f64; 2] = decode(&rf["current_a"])?;
    let vi = 0.5 * (u * i + v * j);
    let norm = (8. * q.z0).sqrt();
    let forward = (u + q.z0 * i).hypot(v + q.z0 * j).powi(2) / (8. * q.z0);
    let reflected = (u - q.z0 * i).hypot(v - q.z0 * j).powi(2) / (8. * q.z0);
    if !close(point.mhz, q.target)
        || !close(2. * u / norm, 1. + x)
        || !close(2. * v / norm, y)
        || !close(u + q.z0 * i, norm)
        || !close(v + q.z0 * j, 0.)
        || !close(forward, 1.)
        || !close(forward, decode(&rf["forward_w"])?)
        || !close(reflected, decode(&rf["reflected_w"])?)
        || !close(vi, decode(&rf["accepted_w"])?)
        || number(&data["fields"]["accepted_w"]).is_some_and(|a| !close(a, vi))
    {
        return Err("板端射频电压、电流、反射或功率不一致".into());
    }
    Ok(true)
}

pub fn assess(data: &Value, reference: Option<&[u8]>) -> Result<Value, String> {
    let q = settings(data)?;
    let mut notes = Vec::<String>::new();
    if data["version"].as_str().is_none_or(str::is_empty) {
        return Err("报告缺少求解器版本".into());
    }
    let mut eligible = true;
    let external = reference.map(Reference::parse).transpose()?;
    let reference = external.as_ref();
    let rows: Vec<Reading> = decode(if data["project"]["coax"].is_object() {
        &data["feed_planes"]["board_samples"]
    } else {
        &data["samples"]
    })?;
    check_grid(&rows, &q)?;
    let (grid, complete) = grid_delta(data, &q, &rows)?;
    let mut shift = None;
    let mut mae = None;
    let mut frequency_detail = "未提供覆盖整个扫频的同模态参考。";
    let mut band_count = 0;
    let mut peak = None;
    let mut efficiency = None;
    let mut rms = None;
    let fields = &data["fields"];
    let has_field = q.wire || fields.is_object();
    if has_field
        && !number(if q.wire {
            &data["target"]["mhz"]
        } else {
            &fields["mhz"]
        })
        .is_some_and(|v| close(v, q.target))
    {
        return Err("场报告频率与工程目标不一致".into());
    }
    if let Some(r) = reference {
        if !close(r.z0_ohm, q.z0) {
            return Err("对照阻抗与板端阻抗不同，请先重归一化".into());
        }
        if r.kind == "simulation" {
            notes.push("跨求解器数值对照，不构成实测验收。".into());
        }
        if !r.conditions_matched {
            notes.push("实物、端口或装配条件尚未确认一致。".into());
        }
        if !r.samples.is_empty() {
            let mut sum = 0.;
            for s in rows
                .iter()
                .filter(|s| s.mhz >= q.band[0] - 1e-8 && s.mhz <= q.band[1] + 1e-8)
            {
                sum += (s.s11_db
                    - at(&r.samples, s.mhz).ok_or("对照曲线未覆盖完整工作频段，禁止外推")?)
                .abs();
                band_count += 1;
            }
            if band_count >= 3
                && r.samples
                    .iter()
                    .filter(|s| s.mhz >= q.band[0] - 1e-8 && s.mhz <= q.band[1] + 1e-8)
                    .count()
                    >= 3
            {
                mae = Some(sum / band_count as f64);
            } else {
                notes.push("工作频段内的独立参考采样少于三点。".into());
            }
            let window: Vec<_> = r
                .samples
                .iter()
                .filter(|s| s.mhz >= q.lo - 1e-8 && s.mhz <= q.hi + 1e-8)
                .map(|s| Reading {
                    mhz: s.mhz,
                    s11_db: s.s11_db,
                    s11_re: None,
                    s11_im: None,
                })
                .collect();
            if r.samples[0].mhz <= q.lo + 1e-8
                && r.samples.last().unwrap().mhz >= q.hi - 1e-8
                && let (Some((a, n)), Some((b, m))) = (dip(&rows), dip(&window))
            {
                let diff = 100. * (a - b).abs() / b;
                if r.same_mode {
                    shift = Some(diff);
                    frequency_detail = "全扫频内部的匹配谷值，按参考频率归一化。";
                    let resolution =
                        100. * ((q.hi - q.lo) / (q.count - 1) as f64).max(
                            window
                                .windows(2)
                                .map(|p| p[1].mhz - p[0].mhz)
                                .fold(0., f64::max),
                        ) / b;
                    if resolution > 1. {
                        eligible = false;
                        notes.push("频率采样间隔超过参考谷值频率的 1%，频率项精度不足。".into());
                    }
                } else {
                    frequency_detail = if n > 1 || m > 1 {
                        "存在多个低谷，未确认同一模态。"
                    } else {
                        "参考未确认匹配模态。"
                    };
                    notes.push(format!(
                        "最低点 {a:.2} 与 {b:.2} MHz 相差 {diff:.2}%，仅作描述，未匹配模态。"
                    ));
                }
            }
        }
        if let Some(f) = &r.radiation {
            if !close(f.mhz, q.target) {
                return Err("参考场频率与求解目标不一致".into());
            }
            if has_field {
                let g = number(if q.wire {
                    &data["target"]["directivity_dbi"]
                } else {
                    &fields["peak_gain_dbi"]
                });
                let eta = if q.wire {
                    Some(100.)
                } else {
                    number(&fields["efficiency_pct"])
                };
                peak = g.zip(f.peak_gain_dbi).map(|(a, b)| (a - b).abs());
                efficiency = eta.zip(f.efficiency_pct).map(|(a, b)| (a - b).abs());
                rms = f
                    .pattern
                    .as_ref()
                    .map(|x| pattern(data, &q, x))
                    .transpose()?;
            }
        }
    } else {
        notes.push("缺少外部对照，仅做内部数值检查。".into());
    }
    let balance = if q.wire {
        number(&data["target"]["power_error"]).map(|v| 100. * v.abs())
    } else {
        if !pcb::Geometry::passed(&data["geometry"], &data["discretization"]) {
            eligible = false;
            notes.push("当前网格几何检查未通过。".into());
        }
        if data["converged"] != true || !number(&data["tail_db"]).is_some_and(|t| t < -40.) {
            eligible = false;
            notes.push("端口时域衰减不足。".into());
        }
        if !complete {
            eligible = false;
            notes.push("相邻网格尚未通过完整收敛检查。".into());
        }
        if fields["reliable"] != true {
            eligible = false;
            notes.push("缺少可靠的目标频点场解。".into());
        }
        if !check_port(data, &q)? {
            eligible = false;
            notes.push("未使用独立电流探针的耦合端口。".into());
        }
        if number(&data["rf"]["max_independent_s11_delta"]).is_some_and(|d| d > 0.001) {
            eligible = false;
            notes.push("独立端口重建残差过大。".into());
        }
        match (
            number(&fields["accepted_w"]),
            number(&fields["radiated_w"]),
            number(&fields["balance"]["dissipated_w"]),
        ) {
            (Some(a), Some(b), Some(c)) if a > 0. && b > 0. && c >= 0. => {
                let loss = ["volume_w", "sheet_edges_w", "components_w"]
                    .iter()
                    .map(|k| number(&fields["balance"][k]).filter(|v| *v >= 0.))
                    .sum::<Option<f64>>();
                if loss.is_some_and(|v| !close(c, v))
                    || !number(&fields["efficiency_pct"]).is_some_and(|v| close(v, 100. * b / a))
                {
                    return Err("功率报告的损耗分量或效率不一致".into());
                }
                loss.map(|_| 100. * (a - b - c).abs() / a)
            }
            _ => None,
        }
    };
    let items = [
        metric(
            "frequency",
            "匹配谷值频率偏差",
            "%",
            1.,
            shift,
            frequency_detail,
        ),
        metric(
            "s11",
            "工作带 S₁₁ 平均绝对误差",
            "dB",
            1.5,
            mae,
            &format!("工作带内 {band_count} 点，板端幅度同频比较。"),
        ),
        metric(
            "delta_s",
            "相邻网格最大 |ΔS₁₁|",
            "",
            0.02,
            grid,
            "全扫频复数反射系数之差的模，按板端计算。",
        ),
        metric(
            "gain",
            "峰值增益偏差",
            "dB",
            0.5,
            peak,
            "按接受功率归一，排除输入失配。",
        ),
        metric(
            "efficiency",
            "辐射效率绝对误差",
            "个百分点",
            5.,
            efficiency,
            "辐射功率除以板端接受功率。",
        ),
        metric(
            "pattern",
            "方向图均方根误差",
            "%",
            3.,
            rms,
            "按立体角加权的归一化线性功率差。",
        ),
        metric(
            "balance",
            "功率平衡误差",
            "%",
            1.,
            balance,
            "端口接受功率扣除辐射、体积、面铜和支路耗散后的残差。",
        ),
    ];
    let verified = reference.is_some_and(|r| r.kind == "measurement" && r.conditions_matched);
    let status = if items.iter().any(|m| m.status == "fail") {
        "fail"
    } else if !eligible || !verified || items.iter().any(|m| m.status != "pass") {
        "unverified"
    } else {
        "pass"
    };
    Ok(
        json!({"status":status,"band_mhz":q.band,"items":items,"notes":notes,"reference":reference.map_or("无外部对照",|r|r.name.as_str()),"kind":reference.map_or("none",|r|r.kind.as_str()),"matched_measurement":verified,"numerical_checks":eligible,"target_mhz":q.target}),
    )
}

pub fn attach(report: &mut Value) -> Result<(), String> {
    report["assessment"] = assess(report, None)?;
    Ok(())
}
