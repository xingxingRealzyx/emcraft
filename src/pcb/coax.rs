//! Uniform TEM line between a board port and a one-port instrument.
//! All public reflection coefficients use the caller's real reference impedance.
use num_complex::Complex64;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;
use std::fmt::Write;

const ETA_0: f64 = 376.730_313_412;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Coax {
    pub length_mm: f64,
    pub inner_diameter_mm: f64,
    pub shield_inner_diameter_mm: f64,
    pub er: f64,
    pub loss_db_per_m: f64,
    pub deembed_mm: f64,
}

impl Coax {
    pub fn validate(&self) -> Result<(), String> {
        if !self.length_mm.is_finite()
            || self.length_mm < 0.
            || !(0.0..=self.length_mm).contains(&self.deembed_mm)
        {
            return Err("同轴线总长须为非负有限值，去嵌长度须在零与总长之间".into());
        }
        if !self.inner_diameter_mm.is_finite()
            || self.inner_diameter_mm <= 0.
            || !self.shield_inner_diameter_mm.is_finite()
            || self.shield_inner_diameter_mm <= self.inner_diameter_mm
        {
            return Err("同轴内导体直径须大于零，屏蔽层内径须大于内导体直径".into());
        }
        if !self.er.is_finite()
            || self.er < 1.
            || !self.loss_db_per_m.is_finite()
            || self.loss_db_per_m < 0.
        {
            return Err("同轴相对介电常数须至少为 1，单程损耗须为非负有限值".into());
        }
        let zc = self.zc_ohm();
        if !zc.is_finite()
            || zc <= 0.
            || !self.delay_ps().is_finite()
            || !(self.loss_db_per_m * (self.length_mm / 1000.)).is_finite()
        {
            return Err("同轴阻抗、时延或衰减超出数值范围".into());
        }
        Ok(())
    }

    /// Real characteristic impedance of a homogeneous nonmagnetic coax.
    pub fn zc_ohm(&self) -> f64 {
        let d = self.inner_diameter_mm;
        let thickness_ratio = (self.shield_inner_diameter_mm - d) / d;
        ETA_0 / (TAU * self.er.sqrt()) * thickness_ratio.ln_1p()
    }

    /// One-way transit time over the entire cable, in picoseconds.
    pub fn delay_ps(&self) -> f64 {
        (self.length_mm / super::C) * self.er.sqrt() * 1000.
    }

    /// Board plane to instrument plane through the entire cable.
    pub fn embed(&self, mhz: f64, z0: f64, gamma: Complex64) -> Result<Complex64, String> {
        self.transfer(mhz, z0, gamma, self.length_mm, false)
    }

    /// Shift a measured instrument-plane reflection towards the board.
    pub fn deembed(&self, mhz: f64, z0: f64, gamma: Complex64) -> Result<Complex64, String> {
        self.transfer(mhz, z0, gamma, self.deembed_mm, true)
    }

    /// Board plane to the retained cable plane, without an ill-conditioned
    /// forward/inverse pair. Full de-embedding is an exact identity here.
    pub fn residual(&self, mhz: f64, z0: f64, gamma: Complex64) -> Result<Complex64, String> {
        self.transfer(mhz, z0, gamma, self.length_mm - self.deembed_mm, false)
    }

    fn transfer(
        &self,
        mhz: f64,
        z0: f64,
        gamma: Complex64,
        mm: f64,
        reverse: bool,
    ) -> Result<Complex64, String> {
        self.validate()?;
        if !mhz.is_finite() || mhz < 0. || !z0.is_finite() || z0 <= 0. || !gamma.is_finite() {
            return Err("频率须非负，参考阻抗须为正，频率、阻抗和复数 S₁₁ 均须为有限值".into());
        }
        if mm == 0. || (mhz == 0. && self.loss_db_per_m == 0.) {
            return Ok(gamma);
        }
        let zc = self.zc_ohm();
        let mismatch = (zc - z0) / (zc + z0);
        if mismatch.abs() >= 1. {
            return Err("参考阻抗与同轴阻抗相差过大，无法可靠换算".into());
        }
        // Reflection sees two traversals. A is a one-way loss in dB.
        let loss = self.loss_db_per_m * (mm / 1000.);
        let amplitude = 10_f64.powf(-loss / 10.);
        let cycles = (mm / super::C) * self.er.sqrt() * (mhz / 500.);
        if !cycles.is_finite() || cycles * f64::EPSILON >= 1. {
            return Err("同轴电长度超出可分辨的相位范围".into());
        }
        if reverse
            && (amplitude < f64::MIN_POSITIVE
                || amplitude * (1. - mismatch * mismatch) <= f64::EPSILON * mismatch.abs())
        {
            return Err("同轴往返衰减过大，无法从仪器端反射可靠恢复负载".into());
        }
        let wave = Complex64::from_polar(amplitude, -TAU * cycles.fract());
        // Represent the line-referenced reflection as a homogeneous pair
        // (n,d). Avoid intermediate impedance poles (including open loads)
        // and avoid exponentiating positive attenuation on the reverse path.
        let scale = gamma.re.abs().max(gamma.im.abs()).max(1.);
        let g = gamma / scale;
        let mut n = g - mismatch / scale;
        let mut d = 1. / scale - mismatch * g;
        if reverse {
            d *= wave;
        } else {
            n *= wave;
        }
        let numerator = n + mismatch * d;
        let denominator = d + mismatch * n;
        let norm = denominator.norm();
        if norm <= 16. * f64::EPSILON * (d.norm() + mismatch.abs() * n.norm()) {
            return Err("参考面变换接近奇点，请检查反射数据、同轴参数及参考阻抗".into());
        }
        // Scale once before complex division to avoid squaring a tiny number.
        let result = (numerator / norm) * (denominator / norm).conj();
        if !result.is_finite() {
            return Err("参考面变换超出数值范围".into());
        }
        Ok(result)
    }
}

enum Format {
    Ri,
    Ma,
    Db,
}

pub(super) struct Options {
    to_mhz: f64,
    pub(super) z0: f64,
    format: Format,
}

fn number(token: Option<&str>, label: &str) -> Result<f64, String> {
    token
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("{label}缺失或不是有限数值"))
}

impl Options {
    pub(super) fn parse(line: &str) -> Result<Self, String> {
        let mut fields = line.split_ascii_whitespace();
        let (mut unit, mut format, mut z0, mut s) = (None, None, None, false);
        while let Some(word) = fields.next() {
            match word.to_ascii_uppercase().as_str() {
                unit_name @ ("HZ" | "KHZ" | "MHZ" | "GHZ") if unit.is_none() => {
                    unit = Some(match unit_name {
                        "HZ" => 1e-6,
                        "KHZ" => 1e-3,
                        "MHZ" => 1.,
                        _ => 1e3,
                    });
                }
                kind @ ("RI" | "MA" | "DB") if format.is_none() => {
                    format = Some(match kind {
                        "RI" => Format::Ri,
                        "DB" => Format::Db,
                        _ => Format::Ma,
                    });
                }
                "S" if !s => s = true,
                "R" if z0.is_none() => {
                    let r = number(fields.next(), "参考阻抗")?;
                    if r <= 0. {
                        return Err("参考阻抗 R 必须大于零".into());
                    }
                    z0 = Some(r);
                }
                "Y" | "Z" | "H" | "G" => return Err("仅支持 Touchstone S 参数".into()),
                _ => return Err(format!("未知或重复的 Touchstone 选项 {word}")),
            }
        }
        Ok(Self {
            to_mhz: unit.unwrap_or(1e3),
            format: format.unwrap_or(Format::Ma),
            z0: z0.unwrap_or(50.),
        })
    }

    /// Touchstone v1 stores one-port and two-port samples on one line.
    pub(super) fn sample<const N: usize>(
        &self,
        line: &str,
    ) -> Result<(f64, [Complex64; N]), String> {
        let mut fields = line.split_ascii_whitespace();
        let freq = number(fields.next(), "频率")?;
        let mhz = freq * self.to_mhz;
        if freq < 0. || !mhz.is_finite() || (freq != 0. && mhz == 0.) {
            return Err("频率为负数或超出可换算范围".into());
        }
        let mut values = [Complex64::ZERO; N];
        for value in &mut values {
            let a = number(fields.next(), "S 参数第一分量")?;
            let b = number(fields.next(), "S 参数第二分量")?;
            *value = match self.format {
                Format::Ri => Complex64::new(a, b),
                Format::Ma if a < 0. => return Err("MA 格式的幅值不能为负数".into()),
                Format::Ma => Complex64::from_polar(a, (b % 360.).to_radians()),
                Format::Db => Complex64::from_polar(10_f64.powf(a / 20.), (b % 360.).to_radians()),
            };
            if !value.is_finite() {
                return Err("S 参数超出数值范围".into());
            }
        }
        if fields.next().is_some() {
            return Err(format!("每个频率点须有 {N} 对 S 参数，请检查端口数"));
        }
        Ok((mhz, values))
    }
}

/// Move a Touchstone v1 one-port S sweep towards the board by `c.deembed_mm`.
/// Emit MHz/RI at the input file's real reference, keeping the frequency grid.
pub fn deembed_s1p(text: &str, c: &Coax) -> Result<String, String> {
    c.validate()?;
    let mut result = format!(
        "! EMCraft TEM de-embedding {} mm toward board\n",
        c.deembed_mm
    );
    let mut options = None;
    let mut previous = None;
    let lines = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    for (i, line) in lines.lines().enumerate() {
        let error = |why: String| format!("Touchstone 第 {} 行，{why}", i + 1);
        let (body, comment) = line
            .split_once('!')
            .map_or((line, None), |(s, c)| (s, Some(c)));
        let body = body.trim();
        if let Some(header) = body.strip_prefix('#') {
            // The first option line governs the whole file (Touchstone v1).
            if options.is_none() {
                let opt = Options::parse(header).map_err(error)?;
                write!(result, "# MHz S RI R {}", opt.z0).unwrap();
                options = Some(opt);
            }
        } else if body.starts_with('[') {
            return Err(error(
                "不支持带关键字的 Touchstone 2.x 文件，请导出 v1 单端口数据".into(),
            ));
        } else if !body.is_empty() {
            let opt = options
                .as_ref()
                .ok_or_else(|| error("数据前缺少 # 选项行".into()))?;
            let (mhz, [gamma]) = opt.sample::<1>(body).map_err(error)?;
            if previous.is_some_and(|f| mhz <= f) {
                return Err(error("采样频率须严格递增".into()));
            }
            previous = Some(mhz);
            let corrected = c.deembed(mhz, opt.z0, gamma).map_err(error)?;
            write!(
                result,
                "{mhz:.16e} {:.16e} {:.16e}",
                corrected.re, corrected.im
            )
            .unwrap();
        }
        if let Some(comment) = comment {
            if !body.is_empty() {
                result.push(' ');
            }
            write!(result, "!{comment}").unwrap();
        }
        result.push('\n');
    }
    if previous.is_none() {
        return Err("Touchstone 文件中没有单端口 S 参数采样点".into());
    }
    Ok(result)
}
