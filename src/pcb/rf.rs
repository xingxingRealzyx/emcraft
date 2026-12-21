//! One distributed Thevenin port and measured two-port fixture removal.
//! All reported fields and electrical observables refer to the physical
//! board, before applying any optional cable reference-plane transforms.
use super::{Complex as C, Pcb, Point, coax::Options};
use serde::Serialize;
use std::f64::consts::TAU;
use std::fmt::Write;

#[derive(Debug, Serialize)]
pub struct RfReport {
    pub board_samples: Vec<Point>,
    pub board_target: Point,
    /// Peak phasors, in the phase reference of a 1 W incident wave.
    pub voltage_v: [f64; 2],
    pub current_a: [f64; 2],
    pub h_loop_a: [f64; 2],
    pub forward_w: f64,
    pub reflected_w: f64,
    pub accepted_w: f64,
    pub source_residual: f64,
    pub max_source_residual: f64,
    pub independent_s11_delta: f64,
    pub max_independent_s11_delta: f64,
    /// These time-domain quantities use the actual simulated pulse.
    pub peak_accepted_w: f64,
    pub net_energy_pj: f64,
    pub max_current_mismatch_a: f64,
}

pub(super) struct Traces {
    // Independently measured board current, magnetic contour, source current.
    currents: Vec<[f64; 3]>,
}

pub(super) fn decode(
    data: &[f32],
    slices: usize,
    z0: f32,
) -> Result<(Vec<f64>, Option<Traces>), String> {
    if slices == 0 || data.is_empty() || !data.len().is_multiple_of(slices) {
        return Err("端口采样长度无效".into());
    }
    if z0 == 0. {
        let v = data
            .chunks_exact(slices)
            .map(|row| row.iter().map(|&v| f64::from(v)).sum())
            .collect();
        return Ok((v, None));
    }
    if slices != 4 || !data.iter().all(|v| v.is_finite()) {
        return Err("射频端口的电压或电流无效".into());
    }
    let mut voltage = Vec::with_capacity(data.len() / 4);
    let mut currents = Vec::with_capacity(data.len() / 4);
    for q in data.chunks_exact(4) {
        voltage.push(q[0] as f64);
        currents.push([q[1] as f64, q[2] as f64, q[3] as f64]);
    }
    Ok((voltage, Some(Traces { currents })))
}

struct Measurement {
    sample: Point,
    v: C,
    i: C,
    h: C,
    source_residual: f64,
    delta: f64,
}
impl Traces {
    pub(super) fn analyse(
        &self,
        p: &Pcb,
        voltage: &[f64],
        source: &[f32],
        dt: f64,
    ) -> Result<RfReport, String> {
        if source.len() != voltage.len()
            || voltage.len() != self.currents.len()
            || voltage.is_empty()
        {
            return Err("射频端口的三个时窗长度不一致".into());
        }
        let z0 = p.z0_ohm;
        let measure = |mhz: f64| -> Result<Measurement, String> {
            // All samples are centered at the native H time. The e^{-jwt}
            // phasor convention matches the far-field and S-parameter code.
            let angle = -TAU * mhz * dt / 1000.;
            let step = C::from_polar(1., angle);
            let mut phase = C::from_polar(1., angle / 2.);
            let (mut v, mut i, mut h, mut vs) = (C::ZERO, C::ZERO, C::ZERO, C::ZERO);
            for ((&u, &[a, b, _]), &e) in voltage.iter().zip(&self.currents).zip(source) {
                v += phase * u;
                i += phase * a;
                h += phase * b;
                vs += phase * f64::from(e);
                phase *= step;
            }
            let incident = v + z0 * i;
            if vs.norm() < 1e-8 || incident.norm() < 1e-8 {
                return Err(format!("{mhz:.2} MHz 的射频端口入射波过小"));
            }
            let gamma = (v - z0 * i) / incident;
            let scale = (8. * z0).sqrt() / incident;
            Ok(Measurement {
                sample: Point::from_gamma(mhz, gamma, z0)?,
                v: v * scale,
                i: i * scale,
                h: h * scale,
                source_residual: ((incident - vs) / vs).norm(),
                delta: (gamma - (2. * v / vs - 1.)).norm(),
            })
        };
        let target = measure(p.target_mhz)?;
        let mut max_source_residual = target.source_residual;
        let mut max_independent_s11_delta = target.delta;
        let mut board_samples = Vec::with_capacity(p.points);
        for j in 0..p.points {
            let q = measure(
                p.start_mhz + (p.stop_mhz - p.start_mhz) * j as f64 / (p.points - 1) as f64,
            )?;
            max_source_residual = max_source_residual.max(q.source_residual);
            max_independent_s11_delta = max_independent_s11_delta.max(q.delta);
            board_samples.push(q.sample);
        }
        let (v, i) = (target.v, target.i);
        let mut peak_accepted_w: f64 = 0.;
        let mut energy = 0.;
        let mut max_current_mismatch_a: f64 = 0.;
        for (&u, &[a, _, drive]) in voltage.iter().zip(&self.currents) {
            peak_accepted_w = peak_accepted_w.max(u * a);
            energy += u * a;
            max_current_mismatch_a = max_current_mismatch_a.max((a - drive).abs());
        }
        Ok(RfReport {
            board_target: target.sample,
            board_samples,
            voltage_v: [v.re, v.im],
            current_a: [i.re, i.im],
            h_loop_a: [target.h.re, target.h.im],
            forward_w: (v + z0 * i).norm_sqr() / (8. * z0),
            reflected_w: (v - z0 * i).norm_sqr() / (8. * z0),
            accepted_w: 0.5 * (v * i.conj()).re,
            source_residual: target.source_residual,
            max_source_residual,
            independent_s11_delta: target.delta,
            max_independent_s11_delta,
            peak_accepted_w,
            net_energy_pj: energy * dt * 1000.,
            max_current_mismatch_a,
        })
    }
}

type Samples<const N: usize> = Vec<(f64, [C; N])>;

fn network<const N: usize>(text: &str) -> Result<(f64, Samples<N>), String> {
    let mut options = None;
    let mut samples: Samples<N> = Vec::new();
    let lines = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    for (i, line) in lines.lines().enumerate() {
        let line = line.split('!').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let error = |why: String| format!("Touchstone 第 {} 行，{why}", i + 1);
        if let Some(head) = line.strip_prefix('#') {
            if options.is_some() {
                return Err(error("重复的选项行，无法确定参考阻抗".into()));
            }
            options = Some(Options::parse(head).map_err(error)?);
        } else if line.starts_with('[') {
            return Err(error("只支持 Touchstone v1，不能读取 2.x 关键字".into()));
        } else {
            let opt = options
                .as_ref()
                .ok_or_else(|| error("数据前缺少 # 选项行".into()))?;
            let row = opt.sample::<N>(line).map_err(error)?;
            if samples.last().is_some_and(|prev| prev.0 >= row.0) {
                return Err(error("频率须严格递增".into()));
            }
            samples.push(row);
        }
    }
    match options {
        Some(opt) if !samples.is_empty() => Ok((opt.z0, samples)),
        _ => Err("Touchstone 文件中没有 S 参数采样点".into()),
    }
}

/// Read Touchstone v1 as its real reference impedance and (MHz, complex Γ).
pub fn parse_s1p(data: &str) -> Result<(f64, Vec<(f64, C)>), String> {
    let (z0, pts) = network::<1>(data)?;
    Ok((z0, pts.into_iter().map(|(f, [v])| (f, v)).collect()))
}

fn at_frequency(rows: &[(f64, [C; 4])], f: f64) -> Result<[C; 4], String> {
    let hi = rows.partition_point(|(x, _)| *x < f);
    for j in [hi, hi.saturating_sub(1)] {
        if let Some(&(x, s)) = rows.get(j)
            && (f - x).abs() <= 8. * f64::EPSILON * x.max(f)
        {
            return Ok(s);
        }
    }
    if hi == 0 || hi == rows.len() {
        return Err(format!("夹具未覆盖 {f:.9} MHz，不允许外推"));
    }
    let (x, a) = rows[hi - 1];
    let (y, b) = rows[hi];
    let t = (f - x) / (y - x);
    Ok(std::array::from_fn(|k| a[k] * (1. - t) + b[k] * t))
}

// Reference 1 = measurement file, reference 2 = both fixture ports.
// Use homogeneous reflections (numerator,denominator) so neither opens nor
// a through line with S11 = S22 = 0 require going via an infinite impedance.
fn remove_fixture(measured: C, [s11, s21, s12, s22]: [C; 4], mismatch: f64) -> Result<C, String> {
    let m = measured + mismatch;
    let r = 1. + mismatch * measured;
    let t = s12 * s21;
    let tol = 64. * f64::EPSILON;
    if t.norm() <= tol || r.norm() <= tol * (1. + mismatch.abs() * measured.norm()) {
        return Err("夹具双向传输过小或参考面换算病态，无法恢复负载".into());
    }
    // Γm = S11 + S12 S21 Γd / (1 - S22 Γd).
    let n = m - s11 * r;
    let d = t * r + s22 * n;
    let bottom = d - mismatch * n;
    let bound = (t * r).norm() + (s22.norm() + mismatch.abs()) * n.norm();
    if !bottom.is_finite() || bottom.norm() <= tol * bound {
        return Err("去嵌接近奇点，请检查夹具方向、衰减及测量数据".into());
    }
    let result = (n - mismatch * d) / bottom;
    if !result.is_finite() {
        return Err("去嵌结果超出复数范围".into());
    }
    Ok(result)
}

/// Remove a measured frequency-dependent fixture, including both reflection
/// terms, from a measured one-port sweep. Fixture port 1 faces the instrument.
/// Returns MHz RI on the original S1P grid at the original S1P reference.
pub fn deembed_s2p(measured_s1p: &str, fixture_s2p: &str) -> Result<String, String> {
    let (z1, measured) = parse_s1p(measured_s1p).map_err(|e| format!("S1P 测量数据，{e}"))?;
    let (z2, fixture) = network::<4>(fixture_s2p).map_err(|e| format!("S2P 夹具，{e}"))?;
    let mismatch = (z1 - z2) / (z1 + z2);
    if mismatch.abs() >= 1. || !(z1 + z2).is_finite() {
        return Err("测量和夹具的参考阻抗相差过大，无法可靠重归一化".into());
    }
    let mut result = format!(
        "! EMCraft fixture removed: S2P port 1 instrument, port 2 DUT, R {z2} ohm\n# MHz S RI R {z1}\n"
    );
    for (mhz, g) in measured {
        let s = at_frequency(&fixture, mhz)?;
        let v = remove_fixture(g, s, mismatch).map_err(|e| format!("{mhz:.9} MHz，{e}"))?;
        writeln!(result, "{mhz:.16e} {:.16e} {:.16e}", v.re, v.im).unwrap();
    }
    Ok(result)
}
