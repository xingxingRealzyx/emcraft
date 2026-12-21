use emcraft::pcb::{Coax, Component, Pcb};
use serde_json::{Value, json};
use std::io::Write;
use std::process::Command;

fn reference() -> Value {
    serde_json::from_str(include_str!("../examples/guarded-patch-report.json")).unwrap()
}
fn settings() -> Coax {
    Coax {
        length_mm: 100.,
        inner_diameter_mm: 0.3,
        shield_inner_diameter_mm: 1.2,
        er: 2.1,
        loss_db_per_m: 1.,
        deembed_mm: 40.,
    }
}
fn pcb() -> Pcb {
    let mut p: Pcb =
        serde_json::from_str(include_str!("../examples/guarded-patch.emcraft")).unwrap();
    p.coax = Some(settings());
    p
}
fn val(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

#[test]
fn cached_report_uses_original_complex_solution_on_both_grids() {
    let r = reference();
    let mut p = pcb();
    let partial = p.replane(r.clone()).unwrap().unwrap();
    assert_eq!(partial["postprocess_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(partial["version"], r["version"]);
    assert_eq!(partial["feed_planes"]["board_samples"], r["samples"]);
    assert_eq!(partial["feed_planes"]["board_target"], r["target"]);
    assert_eq!(partial["target"], partial["samples"][40]);
    assert_ne!(
        partial["samples"],
        partial["feed_planes"]["connector_samples"]
    );
    assert!(partial.get("measured").is_none());
    let c = &partial["convergence"];
    let orig = &r["convergence"];
    assert_eq!(c["coarse_board_samples"], orig["coarse_samples"]);
    assert_ne!(c["coarse_samples"], orig["coarse_samples"]);
    let actual = (0..p.points)
        .map(|i| {
            (val(&c["coarse_samples"][i]["s11_db"]) - val(&partial["samples"][i]["s11_db"])).abs()
        })
        .fold(0., f64::max);
    assert_eq!(actual, val(&c["max_delta_db"]));
    assert_ne!(c["max_delta_db"], orig["max_delta_db"]);
    let text = partial["touchstone"].as_str().unwrap();
    let lines: Vec<_> = text
        .lines()
        .filter(|x| !x.starts_with(['!', '#']))
        .collect();
    for (i, line) in lines.iter().enumerate() {
        let a: Vec<f64> = line
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect();
        for (k, z) in ["mhz", "s11_re", "s11_im"].iter().zip(&a) {
            assert!((val(&partial["samples"][i][*k]) - z).abs() < 1e-12);
        }
    }
    p.coax.as_mut().unwrap().deembed_mm = 0.;
    let at_instrument = p.replane(partial).unwrap().unwrap();
    assert_eq!(
        at_instrument["feed_planes"]["connector_samples"],
        at_instrument["samples"]
    );
    p.coax.as_mut().unwrap().deembed_mm = 100.;
    let full = p.replane(at_instrument).unwrap().unwrap();
    assert_eq!(full["samples"], r["samples"]);
    p.coax = None;
    let direct = p.replane(full).unwrap().unwrap();
    assert!(direct.get("feed_planes").is_none());
    for k in ["samples", "target", "touchstone", "min_s11_index"] {
        assert_eq!(direct[k], r[k]);
    }
    for k in [
        "coarse_samples",
        "max_delta_db",
        "passed",
        "delta_mhz",
        "mae_db",
    ] {
        assert_eq!(direct["convergence"][k], orig[k]);
    }
}

#[test]
fn reject_changed_solver_inputs_and_missing_or_inconsistent_data() {
    let r = reference();
    let p = pcb();
    let mut q = p.clone();
    q.substrate.er += 0.01;
    assert!(q.replane(r.clone()).unwrap().is_none());
    q = p.clone();
    q.components.push(Component {
        name: "J".into(),
        depth_mm: 0.,
        a_mm: [13.5, 8.],
        b_mm: [15., 8.],
        r_ohm: 0.,
        l_nh: 0.,
        c_pf: 0.,
    });
    assert!(q.replane(r.clone()).unwrap().is_none());
    for path in [
        "/target/mhz",
        "/samples/0/s11_im",
        "/convergence/coarse_samples/2/s11_db",
    ] {
        let mut broken = r.clone();
        *broken.pointer_mut(path).unwrap() = json!(15.);
        assert!(p.replane(broken).is_err());
    }
    let mut shifted = p.replane(r).unwrap().unwrap();
    shifted.as_object_mut().unwrap().remove("feed_planes");
    assert!(p.replane(shifted).is_err());
}

#[test]
fn cli_accepts_stdin_and_deembeds_the_correct_reference_plane() {
    use std::process::Stdio;
    let run = |args: &[&str], input: &[u8]| {
        let mut process = Command::new(env!("CARGO_BIN_EXE_emcraft"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        process.stdin.take().unwrap().write_all(input).unwrap();
        process.wait_with_output().unwrap()
    };
    let mut p = pcb();
    p.coax.as_mut().unwrap().deembed_mm = 0.;
    let out = run(
        &["replane", "examples/guarded-patch-report.json", "-"],
        &serde_json::to_vec(&p).unwrap(),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    let dir = std::env::temp_dir().join(format!("emcraft.planes.{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("input.json");
    p.coax.as_mut().unwrap().deembed_mm = 100.;
    for data in [json!(p.coax), json!(&p)] {
        std::fs::write(&path, data.to_string()).unwrap();
        let out = run(
            &["deembed", path.to_str().unwrap(), "-"],
            r["touchstone"].as_str().unwrap().as_bytes(),
        );
        assert!(out.status.success());
        let s = std::str::from_utf8(&out.stdout).unwrap();
        let mut points = 0;
        for line in s
            .lines()
            .filter(|v| !v.starts_with(['!', '#']) && !v.is_empty())
        {
            let a: Vec<f64> = line
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect();
            let base = &r["feed_planes"]["board_samples"][points];
            assert_eq!(a[0], val(&base["mhz"]));
            assert!((a[1] - val(&base["s11_re"])).hypot(a[2] - val(&base["s11_im"])) < 1e-12);
            points += 1;
        }
        assert_eq!(points, p.points);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
