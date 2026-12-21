use emcraft::Project;
use std::io::Write;
use std::process::{Command, Output, Stdio};

const INPUT: &str = include_str!("../examples/dipole.emcraft");

fn project() -> Project {
    serde_json::from_str(INPUT).unwrap()
}

fn cli(mode: &str, input: &str) -> Output {
    let mut process = Command::new(env!("CARGO_BIN_EXE_emcraft"))
        .args([mode, "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    process.wait_with_output().unwrap()
}

#[test]
fn scale_invariance_and_power_balance() {
    let mut p = project();
    p.points = 7;
    let original = p.solve().unwrap();
    p.length_mm *= 2.;
    p.radius_mm *= 2.;
    p.start_mhz /= 2.;
    p.stop_mhz /= 2.;
    p.target_mhz /= 2.;
    let scaled = p.solve().unwrap();
    for (a, b) in original.samples.iter().zip(scaled.samples) {
        assert!((a.r_ohm - b.r_ohm).abs() < 1e-8 && (a.x_ohm - b.x_ohm).abs() < 1e-8);
        assert!(b.power_error < 1e-3);
        assert!(b.vswr >= 1. && b.s11_db < 0.);
        assert!(b.realized_gain_dbi < b.directivity_dbi);
        assert_eq!(b.normalized_power[90], 1.);
        assert!(
            b.normalized_power
                .iter()
                .eq(b.normalized_power.iter().rev())
        );
    }
}

#[test]
fn tuning_replays_without_changing_other_parameters() {
    for target in [2240., 2450., 2613.123] {
        let mut p = project();
        p.points = 7;
        p.target_mhz = target;
        let result = p.tune().unwrap();
        assert!(result.target.x_ohm.abs() < 0.05);
        assert!(result.tuning.as_ref().unwrap().original_x_ohm.abs() > 0.05);
        p.length_mm = result.project.length_mm;
        assert_eq!(p, result.project);
        let replay = p.solve().unwrap();
        assert_eq!(replay.touchstone, result.touchstone);
        assert_eq!(result.target.mhz, target);
    }
}

#[test]
fn port_normalization_and_export_use_same_samples() {
    let mut p = project();
    p.points = 4;
    let z = p.solve().unwrap().target;
    p.z0_ohm = 75.;
    let r = p.solve().unwrap();
    assert_eq!(z.r_ohm, r.target.r_ohm);
    assert_ne!(z.s11_db, r.target.s11_db);
    assert!(r.samples.iter().all(|s| s.mhz != r.target.mhz));
    assert_eq!(r.touchstone.lines().nth(1), Some("# MHz S RI R 75"));
    assert_eq!(r.touchstone.lines().count(), p.points + 2);
    for (line, s) in r.touchstone.lines().skip(2).zip(&r.samples) {
        let row: Vec<f64> = line
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        assert!((row[0] - s.mhz).abs() < 1e-9);
        assert!((row[1] - s.s11_re).abs() < 1e-12);
        assert!((row[2] - s.s11_im).abs() < 1e-12);
    }
    let export = cli("s1p", &serde_json::to_string(&p).unwrap());
    assert!(export.status.success());
    assert_eq!(export.stdout, r.touchstone.as_bytes());
}

#[test]
fn reject_unsupported_physics_and_invalid_scans() {
    let p = project();
    for bad in [
        Project {
            model: "pcb".into(),
            ..p.clone()
        },
        Project {
            radius_mm: 0.,
            ..p.clone()
        },
        Project {
            radius_mm: 1.,
            ..p.clone()
        },
        Project {
            length_mm: 0.01,
            ..p.clone()
        },
        Project {
            length_mm: 99.,
            ..p.clone()
        },
        Project {
            points: 0,
            ..p.clone()
        },
        Project {
            points: 502,
            ..p.clone()
        },
        Project {
            z0_ohm: f64::NAN,
            ..p.clone()
        },
        Project {
            target_mhz: 3000.,
            ..p.clone()
        },
        Project {
            stop_mhz: 2200.,
            ..p.clone()
        },
        Project {
            start_mhz: -1.,
            ..p.clone()
        },
        Project {
            format: "emcraft/2".into(),
            ..p.clone()
        },
    ] {
        assert!(bad.solve().is_err());
        assert!(bad.tune().is_err());
    }
    let rejected = cli("solve", &INPUT.replacen('{', "{\"ground_plane\":true,", 1));
    assert!(!rejected.status.success() && rejected.stdout.is_empty());
    assert!(
        String::from_utf8(rejected.stderr)
            .unwrap()
            .contains("ground_plane")
    );
}

#[test]
fn refuse_tuning_outside_allowed_geometry() {
    let mut p = project();
    p.radius_mm = 0.6;
    p.target_mhz = 2700.;
    assert!(p.validate().is_ok());
    assert!(p.tune().is_err());
}

#[test]
fn cli_json_roundtrip() {
    let out = cli("tune", INPUT);
    assert!(out.status.success());
    let tuned: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let replay = cli("solve", &tuned["project"].to_string());
    assert!(replay.status.success());
    let reloaded: serde_json::Value = serde_json::from_slice(&replay.stdout).unwrap();
    assert_eq!(tuned["touchstone"], reloaded["touchstone"]);
    assert_eq!(reloaded["samples"].as_array().unwrap().len(), 101);
}
