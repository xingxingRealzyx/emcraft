//! Frequency-domain, reduced-kernel thin-wire EFIE. Units in this module are SI.
//! Exp(+jwt), 1 V delta gap at the origin, open ends, free space.
//! See docs/numerics.md for the integral, discretisation and validity limits.
use crate::Sample;
use num_complex::Complex64 as C;
use std::f64::consts::{PI, TAU};

pub const LIGHT: f64 = 299_792_458.;
const ETA: f64 = 376.730_313_412;

// Positive nodes of Gauss-Legendre order 12 on [-1,1].
const GL: [(f64, f64); 6] = [
    (0.1252334085114689, 0.2491470458134028),
    (0.3678314989981802, 0.2334925365383548),
    (0.5873179542866175, 0.2031674267230659),
    (0.7699026741943047, 0.1600783285433462),
    (0.9041172563704749, 0.1069393259953184),
    (0.9815606342467192, 0.04717533638651183),
];

// Autocorrelation of a unit rooftop function and its second derivative.
fn correlation(t: f64) -> (f64, f64) {
    let x = t.abs();
    if x <= 1. {
        (2. / 3. - x * x + x * x * x / 2., 3. * x - 2.)
    } else {
        ((2. - x).powi(3) / 6., 2. - x)
    }
}

struct Weight {
    distance: f64,
    vector: f64,
    charge: f64,
}

pub struct Wire {
    step: f64,
    offsets: Vec<Vec<Weight>>,
}

impl Wire {
    pub fn new(length_mm: f64, radius_mm: f64, n: usize) -> Self {
        // Integer offset d between two basis centres. Integrate over the
        // relative displacement, splitting at every knot of the cubic.
        let step = length_mm * 1e-3 / n as f64;
        let a = radius_mm * 1e-3 / step;
        let offsets = (0..n - 1)
            .map(|d| {
                let d = d as f64;
                let mut weights = Vec::with_capacity(48);
                for i in -2..2 {
                    // d+t=a*sinh(u) removes the near-singular 1/R term exactly.
                    let left = ((d + i as f64) / a).asinh();
                    let right = ((d + i as f64 + 1.) / a).asinh();
                    let half = (right - left) * 0.5;
                    for (x, w) in GL {
                        for q in [-x, x] {
                            let u = left + (1. + q) * half;
                            let (b, dd) = correlation(a * u.sinh() - d);
                            weights.push(Weight {
                                distance: a * u.cosh(),
                                vector: w * half * b,
                                charge: w * half * dd,
                            });
                        }
                    }
                }
                weights
            })
            .collect();
        Self { step, offsets }
    }

    fn currents(&self, kh: f64) -> Result<Vec<C>, String> {
        let z: Vec<_> = self
            .offsets
            .iter()
            .map(|weights| {
                let mut sum = C::default();
                for w in weights {
                    let (s, c) = (kh * w.distance).sin_cos();
                    sum += C::new(c, -s) * (kh * kh * w.vector + w.charge);
                }
                C::i() * sum * (ETA / (4. * PI * kh))
            })
            .collect();

        // I(-z)=I(z). Keep only the centre and positive half. The two
        // endpoints carry zero current and don't have unknown coefficients.
        let n = z.len().div_ceil(2);
        let mut m = vec![C::default(); n * (n + 1)];
        for i in 0..n {
            m[i * (n + 1)] = z[i];
            for j in 1..n {
                m[i * (n + 1) + j] = z[i.abs_diff(j)] + z[i + j];
            }
        }
        m[n] = C::ONE;
        eliminate(&mut m, n)
    }

    pub fn impedance(&self, mhz: f64) -> Result<C, String> {
        let kh = TAU * mhz * 1e6 * self.step / LIGHT;
        let z = self.currents(kh)?[0].inv();
        check_impedance(z)?;
        Ok(z)
    }

    pub fn sample(&self, mhz: f64, z0: f64) -> Result<Sample, String> {
        let kh = TAU * mhz * 1e6 * self.step / LIGHT;
        let currents = self.currents(kh)?;
        let z = currents[0].inv();
        check_impedance(z)?;
        let reflection = (z - z0) / (z + z0);
        let rho = reflection.norm();
        // Integrate the Fourier transform of each triangular basis exactly.
        // Azimuthal symmetry; mirror the first quadrant about broadside.
        let mut pattern = Vec::with_capacity(181);
        let mut integral = 0.;
        for j in 0..=90 {
            let angle = (j as f64).to_radians();
            let u = kh * angle.cos();
            let sinc = if u.abs() < 1e-8 {
                1.
            } else {
                (0.5 * u).sin() / (0.5 * u)
            };
            let mut sum = currents[0];
            for (i, current) in currents.iter().enumerate().skip(1) {
                sum += current * (2. * (i as f64 * u).cos());
            }
            let power = sum.norm_sqr() * (angle.sin() * sinc * sinc).powi(2);
            pattern.push(power);
            let w = match j {
                0 | 90 => 1.,
                j if j % 2 == 0 => 2.,
                _ => 4.,
            };
            integral += w * power * angle.sin();
        }
        integral *= 2. * PI / 540.;
        let peak = pattern.iter().copied().fold(0., f64::max);
        let d = 2. * peak / integral;
        let radiated = ETA * kh * kh / (16. * PI) * integral;
        let accepted = 0.5 * currents[0].re;
        let mismatch = (radiated / accepted - 1.).abs();
        if !d.is_finite() || !mismatch.is_finite() || mismatch > 0.01 || rho >= 1. {
            return Err(format!(
                "{mhz:.4} MHz 的功率平衡校验失败，请检查细线模型适用范围"
            ));
        }
        for p in &mut pattern {
            *p /= peak;
        }
        for i in (0..90).rev() {
            pattern.push(pattern[i]);
        }
        Ok(Sample {
            mhz,
            r_ohm: z.re,
            x_ohm: z.im,
            s11_re: reflection.re,
            s11_im: reflection.im,
            s11_db: 20. * rho.max(1e-15).log10(),
            vswr: (1. + rho) / (1. - rho),
            directivity_dbi: 10. * d.log10(),
            realized_gain_dbi: 10. * (d * (1. - rho * rho)).log10(),
            power_error: mismatch,
            normalized_power: pattern,
        })
    }
}

fn check_impedance(z: C) -> Result<(), String> {
    if !z.is_finite() || z.re <= 0. {
        return Err("无有效被动端口解".into());
    }
    Ok(())
}

fn eliminate(m: &mut [C], n: usize) -> Result<Vec<C>, String> {
    let stride = n + 1;
    for k in 0..n {
        let mut pivot = k;
        for i in k + 1..n {
            if m[i * stride + k].norm_sqr() > m[pivot * stride + k].norm_sqr() {
                pivot = i;
            }
        }
        if m[pivot * stride + k].norm_sqr() < 1e-24 {
            return Err("矩阵奇异，无法求解电流".into());
        }
        if k != pivot {
            for j in k..=n {
                m.swap(k * stride + j, pivot * stride + j);
            }
        }
        let (head, tail) = m.split_at_mut((k + 1) * stride);
        let row = &head[k * stride..];
        for target in tail.chunks_exact_mut(stride) {
            let factor = target[k] / row[k];
            for j in k + 1..=n {
                target[j] -= factor * row[j];
            }
        }
    }
    let mut x = vec![C::default(); n];
    for i in (0..n).rev() {
        let row = &m[i * stride..];
        let mut rhs = row[n];
        for j in i + 1..n {
            rhs -= row[j] * x[j];
        }
        x[i] = rhs / row[i];
    }
    Ok(x)
}
