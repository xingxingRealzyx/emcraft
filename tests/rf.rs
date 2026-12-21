use emcraft::pcb::rf::{deembed_s2p, parse_s1p};
use num_complex::Complex64 as C;
use std::fmt::Write as _;

fn near(a: C, b: C) {
    assert!((a - b).norm() < 2e-12, "{a} != {b}");
}

#[test]
fn lossy_asymmetric_fixture_and_load_at_different_references() {
    // Independently compute the input voltage/current of a series R-L,
    // shunt G-C ladder. The S2P is a conversion from ABCD at a different R.
    let mut measured = String::from("# GHz S RI R 75\n");
    let mut fixture = String::from("# kHz S RI R 50\n");
    let mut expected = vec![];
    for (i, load) in [
        C::ONE,
        -C::ONE,
        C::ZERO,
        C::new(-0.43, 0.31),
        C::new(0.14, -0.57),
    ]
    .into_iter()
    .enumerate()
    {
        let f = 1. + i as f64 * 0.325;
        let z = C::new(7., 12. * f);
        let y = C::new(0.008, 0.004 * f);
        let v = 1. + load;
        let current = (1. - load) / 75. + y * v;
        let input = v + z * current;
        let m = (input - 75. * current) / (input + 75. * current);
        writeln!(measured, "{f} {} {}", m.re, m.im).unwrap();
        let a = 1. + z * y;
        let b = z / 50.;
        let c = y * 50.;
        let d = a + b + c + 1.;
        let reflect = (a + b - c - 1.) / d;
        let trans = 2. / d;
        let reverse = (-a + b - c + 1.) / d;
        writeln!(
            fixture,
            "{} {} {} {} {} {} {} {} {}",
            f * 1e6,
            reflect.re,
            reflect.im,
            trans.re,
            trans.im,
            trans.re,
            trans.im,
            reverse.re,
            reverse.im
        )
        .unwrap();
        expected.push((f * 1e3, load));
    }
    let text = deembed_s2p(&measured, &fixture).unwrap();
    let (z, actual) = parse_s1p(&text).unwrap();
    assert_eq!(z, 75.);
    assert_eq!(actual.len(), expected.len());
    for ((f, g), (mhz, reflected)) in actual.into_iter().zip(expected) {
        assert_eq!(f, mhz);
        near(g, reflected);
    }
}

#[test]
fn complex_interpolation_across_phase_wrap_keeps_measurement_grid() {
    // Interpolate the complex amplitudes of both transmission directions,
    // including a different, constant reverse loss and phase.
    let fixture =
        "\u{feff}# GHz S MA R 50\r1 0 0 0.8 170 0.5 90 0 0\r3 0 0 0.8 -170 0.5 90 0 0 ! GHz\r";
    let measured = "# Hz S DB R 50\n2000000000 -20 -90 ! center only\n";
    let (z, s) = parse_s1p(&deembed_s2p(measured, fixture).unwrap()).unwrap();
    assert_eq!(z, 50.);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].0, 2000.);
    near(s[0].1, C::new(0.1 / (0.4 * 10_f64.to_radians().cos()), 0.));
    let (_, v) = parse_s1p("#\n1 1 -90").unwrap();
    assert_eq!(v[0].0, 1000.);
    near(v[0].1, -C::I);
}

#[test]
fn no_extrapolation_no_clipping_and_no_singular_inversions() {
    let sample = "# MHz S RI\n1 0.6 0\n";
    let half = "# MHz S RI\n1 0 0 0.5 0 1 0 0 0";
    let (_, v) = parse_s1p(&deembed_s2p(sample, half).unwrap()).unwrap();
    near(v[0].1, C::new(1.2, 0.));
    for bad in [
        "# MHz S RI\n1 0 0 0 0 1 0 0 0",
        "# MHz S RI\n1 0 0 1 0 0 0 0 0",
        "# MHz S RI\n1 0 0 0.6 0 0.5 0 -0.5 0",
        "# MHz S RI\n1 0 0 1e-20 0 1 0 0 0",
        "# MHz S RI\n1 0 0 1 0 1 0 0",
        "# MHz S RI\n1 0 0 1 0 1 0 0 0 0 0",
        "# MHz S RI\n2 0 0 1 0 1 0 0 0",
        "# MHz S RI\n0 0 0 1 0 1 0 0 0",
        "# MHz S MA\n1 0 0 1 0 -1 0 0 0",
        "# MHz S RI\n1 0 0 1 0 NaN 0 0 0",
        "# MHz S RI\n1 0 0 1 0 1 0 0 0\n1 0 0 1 0 1 0 0 0",
    ] {
        assert!(deembed_s2p(sample, bad).is_err(), "{bad}");
    }
    for invalid in [
        "",
        "1 0 0",
        "# MHz S RI\n",
        "# S\n# RI\n1 0 0",
        "# S R -1\n1 0 0",
        "[Version] 2.0",
        "# MHz Y RI\n1 1 0",
        "# MHz S RI\n1 0 0\n0.5 0 0",
        "# MHz S RI\n1 inf 0",
    ] {
        assert!(parse_s1p(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn cli_takes_fixture_first_and_measurement_on_stdin() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let path = std::env::temp_dir().join(format!("emcraft-{}-rf.s2p", std::process::id()));
    let mut fixture = std::fs::File::create_new(&path).unwrap();
    writeln!(fixture, "# MHz S RI R 50\n100 0 0 0 -0.5 0 -0.5 0 0").unwrap();
    drop(fixture);
    let mut child = Command::new(env!("CARGO_BIN_EXE_emcraft"))
        .arg("deembed-s2p")
        .arg(&path)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"# MHz S RI\n100 -0.1 0.05\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(output.status.success());
    let (_, samples) = parse_s1p(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    near(samples[0].1, C::new(0.4, -0.2));
}

#[cfg(target_os = "macos")]
#[test]
fn one_edge_agrees_with_legacy_and_wide_lossy_port_closes_power_balance() {
    use emcraft::pcb::{Coax, Pcb, Precision};
    let mut p: Pcb = serde_json::from_str(include_str!("../examples/patch.emcraft")).unwrap();
    p.target_mhz = 8055.; // not on sweep grid
    let legacy = p.solve().unwrap();
    assert!(legacy.rf.is_none());
    p.precision = Some(Precision {
        conformal: false,
        coupled_port: true,
        ..Default::default()
    });
    let point = p.solve().unwrap();
    assert_eq!(point.discretization.port_edges, 1);
    for (a, b) in legacy.samples.iter().zip(&point.samples) {
        assert!((a.s11_re - b.s11_re).hypot(a.s11_im - b.s11_im) < 2e-5);
    }
    p.port_width_mm = 1.2;
    p.z0_ohm = 75.;
    p.fabrication = Some(
        serde_json::from_str(
            r#"{"dielectrics":[
        {"name":"outer","thickness_mm":0.35,"er":3.3,"loss_tangent":0.04},
        {"name":"core","thickness_mm":0.65,"er":5.1,"loss_tangent":0.01}
    ]}"#,
        )
        .unwrap(),
    );
    p.coax = Some(Coax {
        length_mm: 15.,
        inner_diameter_mm: 0.3,
        shield_inner_diameter_mm: 1.3,
        er: 2.1,
        loss_db_per_m: 1.,
        deembed_mm: 0.,
    });
    let wide = p.fields().unwrap();
    assert!(wide.discretization.port_edges >= 3);
    let q = wide.rf.unwrap();
    assert_eq!(q.board_samples.len(), p.points);
    assert_eq!(q.board_target.mhz, p.target_mhz);
    assert_eq!(
        q.board_target.s11_re,
        wide.feed_planes.as_ref().unwrap().board_target.s11_re
    );
    assert!((q.board_target.s11_re - wide.target.s11_re).abs() > 1e-4);
    let phasor = |[r, i]: [f64; 2]| C::new(r, i);
    let (v, i) = (phasor(q.voltage_v), phasor(q.current_a));
    near(v + p.z0_ohm * i, C::new((8. * p.z0_ohm).sqrt(), 0.));
    near(v / i, C::new(q.board_target.r_ohm, q.board_target.x_ohm));
    assert!((phasor(q.h_loop_a) - i).norm() > 1e-5);
    assert!((q.forward_w - 1.).abs() < 1e-12);
    assert!((q.accepted_w + q.reflected_w - 1.).abs() < 1e-12);
    assert!((wide.fields.unwrap().accepted_w - q.accepted_w).abs() < 1e-12);
    assert!(q.max_source_residual < 1e-5 && q.max_independent_s11_delta < 1e-5);
    assert!(q.net_energy_pj > 0. && q.max_current_mismatch_a < 1e-6);
    assert!(q.peak_accepted_w > 0. && q.peak_accepted_w <= 1. / (4. * p.z0_ohm) + 1e-7);
}
