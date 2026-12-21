//! Independent numerical regression. The input decks, extraction procedure and
//! scope of these tolerances are documented in tests/reference/README.md.
use emcraft::{Project, Report};
use std::sync::OnceLock;

fn report() -> &'static Report {
    static REPORT: OnceLock<Report> = OnceLock::new();
    REPORT.get_or_init(|| {
        let p: Project = serde_json::from_str(include_str!("../examples/dipole.emcraft")).unwrap();
        p.solve().expect("reference dipole must solve")
    })
}

fn rows<const N: usize>(csv: &str) -> Vec<[f64; N]> {
    csv.lines()
        .skip(1)
        .map(|line| {
            let values: Vec<f64> = line.split(',').map(|v| v.parse().unwrap()).collect();
            values.try_into().expect("unexpected CSV width")
        })
        .collect()
}

#[derive(Default)]
struct MaxError {
    value: f64,
    at: f64,
}

impl MaxError {
    fn update(&mut self, at: f64, actual: f64, reference: f64) {
        let error = (actual - reference).abs();
        assert!(error.is_finite(), "non-finite result at {at}");
        if error > self.value {
            *self = Self { value: error, at };
        }
    }

    fn check(&self, quantity: &str, limit: f64, axis: &str) {
        let message = format!(
            "{quantity} max |Δ| = {:.6} at {} {axis}, limit = {limit}",
            self.value, self.at
        );
        println!("{message}");
        assert!(self.value <= limit, "{message}");
    }
}

#[test]
fn nec2c_frequency_sweep() {
    let reference = rows::<5>(include_str!("reference/reference_39.csv"));
    let samples = &report().samples;
    assert_eq!(reference.len(), 101);
    assert_eq!(samples.len(), reference.len());
    let mut r = MaxError::default();
    let mut x = MaxError::default();
    let mut s11 = MaxError::default();
    let mut directivity = MaxError::default();
    for (i, (sample, [mhz, re, im, dbi, db])) in samples.iter().zip(reference).enumerate() {
        assert_eq!(mhz, 2200. + 5. * i as f64);
        assert_eq!(sample.mhz, mhz);
        r.update(mhz, sample.r_ohm, re);
        x.update(mhz, sample.x_ohm, im);
        s11.update(mhz, sample.s11_db, db);
        // NEC's total power gain excludes port mismatch. For a lossless
        // centre-fed dipole, the broadside value equals the peak directivity.
        directivity.update(mhz, sample.directivity_dbi, dbi);
    }
    r.check("R (Ω)", 2.0, "MHz");
    x.check("X (Ω)", 5.0, "MHz");
    s11.check("S11 (dB)", 0.8, "MHz");
    directivity.check("D (dBi)", 0.01, "MHz");
}

#[test]
fn nec2c_polar_pattern_at_2450_mhz() {
    let reference = rows::<2>(include_str!("reference/angle_39.csv"));
    let target = &report().target;
    assert_eq!(target.mhz, 2450.);
    assert_eq!(reference.len(), 181);
    assert_eq!(target.normalized_power.len(), reference.len());
    let mut error = MaxError::default();
    for (i, [theta, dbi]) in reference.into_iter().enumerate() {
        assert_eq!(theta, i as f64);
        let power = target.normalized_power[i];
        if i == 0 || i == 180 {
            // NEC's -999.99 dBi is a sentinel. Check the axial nulls in
            // linear units, without taking log10(0) or dropping those rows.
            assert_eq!(dbi, -999.99);
            assert!((0.0..=1e-12).contains(&power), "missing null at {theta}°");
        } else {
            error.update(theta, target.directivity_dbi + 10. * power.log10(), dbi);
        }
    }
    error.check("D(θ) (dBi)", 0.03, "deg");
}
