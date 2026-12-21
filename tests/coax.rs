use emcraft::pcb::{Coax, coax::deembed_s1p};
use num_complex::Complex64 as C;
use std::f64::consts::{LN_10, TAU};

fn cable() -> Coax {
    Coax {
        length_mm: 149.896229,
        inner_diameter_mm: 0.5,
        shield_inner_diameter_mm: 2.,
        er: 4.,
        loss_db_per_m: 2.75,
        deembed_mm: 43.,
    }
}

fn near(a: C, b: C) {
    assert!((a - b).norm() < 2e-12, "{a} vs {b}");
}

// Independent voltage/current ABCD solution. Works for an open or a short.
fn abcd(line: &Coax, mm: f64, mhz: f64, reference: f64, s: C) -> C {
    let zc = (376.730313412 / TAU) * (line.shield_inner_diameter_mm / line.inner_diameter_mm).ln()
        / line.er.sqrt();
    let distance = mm * 1e-3;
    let gl = C::new(
        distance * line.loss_db_per_m * LN_10 / 20.,
        TAU * mhz * 1e6 * distance * line.er.sqrt() / 299792458.,
    );
    let v = C::ONE + s;
    let i = (C::ONE - s) / reference;
    let vin = gl.cosh() * v + zc * gl.sinh() * i;
    let iin = gl.sinh() * v / zc + gl.cosh() * i;
    (vin - reference * iin) / (vin + reference * iin)
}

#[test]
fn agrees_with_abcd_for_mismatched_lines_and_partial_removal() {
    let mut line = cable();
    assert!((line.delay_ps() - 1000.).abs() < 1e-11);
    assert!((line.zc_ohm() - 376.730313412 * 2_f64.ln() / TAU).abs() < 1e-12);
    for z in [20., 50., 75., 112.] {
        for f in [0., 1., 250., 1500., 2450., 19999.99] {
            for g in [
                C::ZERO,
                C::ONE,
                -C::ONE,
                C::new(-0.46, 0.12),
                C::new(1.1, 0.05),
            ] {
                let instrument = line.embed(f, z, g).unwrap();
                near(instrument, abcd(&line, line.length_mm, f, z, g));
                for removed in [0., 43., line.length_mm] {
                    line.deembed_mm = removed;
                    let measured = line.deembed(f, z, instrument).unwrap();
                    near(measured, abcd(&line, line.length_mm - removed, f, z, g));
                    near(measured, line.residual(f, z, g).unwrap());
                }
                assert_eq!(line.residual(f, z, g).unwrap(), g);
            }
        }
    }
}

#[test]
fn matched_line_uses_round_trip_phase_and_loss() {
    let mut line = cable();
    let z = line.zc_ohm();
    line.loss_db_per_m = 3000. / line.length_mm; // 3 dB in one direction
    line.deembed_mm = line.length_mm;
    let factor = 10_f64.powf(-6. / 20.);
    near(line.embed(125., z, C::ONE).unwrap(), C::new(0., -factor));
    near(line.deembed(125., z, C::new(0., -factor)).unwrap(), C::ONE);
    line.loss_db_per_m = 0.;
    let g = C::new(0.33, -0.2);
    for mhz in [2.5, 450., 900., 12000.] {
        let rotated = line.embed(mhz, z, g).unwrap();
        assert!((rotated.norm() - g.norm()).abs() < 1e-14);
    }
}

#[test]
fn quarter_wave_mismatch_transforms_a_matched_load() {
    let line = Coax {
        er: 1.,
        inner_diameter_mm: 1.,
        shield_inner_diameter_mm: (75. * TAU / 376.730313412).exp(),
        length_mm: 74.9481145,
        deembed_mm: 74.9481145,
        loss_db_per_m: 0.,
    };
    near(line.embed(1000., 50., C::ONE).unwrap(), -C::ONE);
    near(line.embed(1000., 50., -C::ONE).unwrap(), C::ONE);
    // For Zc=75 ohm and ZL=50 ohm, Zin=112.5 ohm -> S11=5/13.
    near(
        line.embed(1000., 50., C::ZERO).unwrap(),
        C::new(5. / 13., 0.),
    );
    near(
        line.deembed(1000., 50., C::new(5. / 13., 0.)).unwrap(),
        C::ZERO,
    );
    // An active load at the pole cannot be represented by a finite S11.
    assert!(line.embed(1000., 50., C::new(13. / 5., 0.)).is_err());
}

#[test]
fn rejects_invalid_dimensions_and_unrecoverable_inversion() {
    let mut c = cable();
    let edits: [fn(&mut Coax); 8] = [
        |a| a.er = 0.9,
        |a| a.length_mm = -1.,
        |a| a.inner_diameter_mm = 0.,
        |a| a.shield_inner_diameter_mm = a.inner_diameter_mm,
        |a| a.loss_db_per_m = -0.1,
        |a| a.deembed_mm = a.length_mm + 1.,
        |a| a.deembed_mm = f64::NAN,
        |a| a.length_mm = f64::INFINITY,
    ];
    for edit in edits {
        let mut bad = c.clone();
        edit(&mut bad);
        assert!(bad.validate().is_err());
        assert!(bad.embed(100., 50., C::ZERO).is_err());
    }
    let mut fields = serde_json::to_value(&c).unwrap();
    fields["extra"] = serde_json::json!(1);
    assert!(serde_json::from_value::<Coax>(fields).is_err());
    assert!(c.embed(-1., 50., C::ZERO).is_err());
    assert!(c.embed(1., 0., C::ZERO).is_err());
    assert!(c.embed(1., 50., C::new(0., f64::NAN)).is_err());
    c.deembed_mm = c.length_mm;
    c.loss_db_per_m = 1e6;
    let reflected = c.embed(1000., 50., C::ONE).unwrap();
    near(
        reflected,
        C::new((c.zc_ohm() - 50.) / (c.zc_ohm() + 50.), 0.),
    );
    assert!(c.deembed(1000., 50., reflected).is_err());
    assert_eq!(c.residual(1000., 50., C::ONE).unwrap(), C::ONE);
    c.length_mm = 0.;
    c.deembed_mm = 0.;
    assert_eq!(c.embed(1000., 50., C::ONE).unwrap(), C::ONE);
}

fn read_ri(text: &str) -> Vec<(f64, C)> {
    text.lines()
        .filter_map(|line| {
            let data = line.split('!').next().unwrap().trim();
            if data.is_empty() || data.starts_with('#') {
                return None;
            }
            let a: Vec<f64> = data
                .split_ascii_whitespace()
                .map(|t| t.parse().unwrap())
                .collect();
            assert_eq!(a.len(), 3);
            Some((a[0], C::new(a[1], a[2])))
        })
        .collect()
}

#[test]
fn touchstone_units_formats_reference_and_comments() {
    let c = cable();
    let expected = abcd(&c, -c.deembed_mm, 2250., 75., C::new(0., -0.5));
    for (unit, freq) in [
        ("GHz", "2.25"),
        ("mhz", "2250"),
        ("KHZ", "2.25E6"),
        ("hZ", "2250000000"),
    ] {
        for (format, values) in [
            ("ri", "0 -0.5"),
            ("ma", "0.5 270"),
            ("DB", "-6.020599913279624 -90"),
        ] {
            let s = format!(
                "\u{feff}! VNA\r\n# {unit} s {format} r 75 ! input\r{freq}\t{values} ! sample\n"
            );
            let output = deembed_s1p(&s, &c).unwrap();
            assert!(output.contains("# MHz S RI R 75"));
            assert!(output.contains("! VNA") && output.contains("! sample"));
            let points = read_ri(&output);
            assert_eq!(points.len(), 1);
            assert_eq!(points[0].0, 2250.);
            near(points[0].1, expected);
        }
    }
}

#[test]
fn touchstone_defaults_and_identity_keep_complex_data() {
    let c = Coax {
        deembed_mm: 0.,
        ..cable()
    };
    let result = deembed_s1p("! example\n#\n0 0 30\n1.25 2 90\n", &c).unwrap();
    assert!(result.contains("# MHz S RI R 50"));
    let points = read_ri(&result);
    assert_eq!(points.len(), 2);
    assert_eq!(points[0], (0., C::ZERO));
    assert_eq!(points[1].0, 1250.);
    near(points[1].1, C::new(0., 2.));
    let s = "# R 64 RI Hz\n# GHz ma\n1 -0.5 0.25\n";
    assert_eq!(
        read_ri(&deembed_s1p(s, &c).unwrap()),
        vec![(1e-6, C::new(-0.5, 0.25))]
    );
}

#[test]
fn touchstone_rejects_ambiguous_or_incomplete_sweeps() {
    for input in [
        "",
        "! no points",
        "# MHz S RI",
        "1 2 3",
        "[Version] 2.0\n#\n1 2 3",
        "# MHz S RI R 50 60\n1 2 3",
        "# THz S MA\n1 2 3",
        "# G\n1 2 3",
        "# Z RI\n1 2 3",
        "# RI MA\n1 2 3",
        "# Hz MHz\n1 2 3",
        "# R NaN\n1 2 3",
        "# R 0\n1 2 3",
        "# R\n1 2 3",
        "#\n1 -1 3",
        "#\n1 2",
        "#\n1 2 3 4 5 6 7 8 9",
        "#\n1 2 3\n1 2 3",
        "#\n2 2 3\n1 2 3",
        "#\n-1 2 3",
        "#\n1 2 inf",
        "# DB\n1 1e10 1",
    ] {
        assert!(deembed_s1p(input, &cable()).is_err(), "{input}");
    }
    let err = deembed_s1p("! header\r\n# RI\r\n1 NaN 0", &cable()).unwrap_err();
    assert!(err.contains("第 3 行"), "{err}");
}
