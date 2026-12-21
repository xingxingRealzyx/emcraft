use emcraft::pcb::{Pcb, convergence::compare};
use serde_json::{Value, json};
use std::process::Command;

fn sweep(mesh: &str, db: [f64; 5]) -> Value {
    let mut project: Value =
        serde_json::from_str(include_str!("../examples/patch.emcraft")).unwrap();
    project["mesh"] = json!(mesh);
    project["points"] = json!(db.len());
    let samples: Vec<_> = db
        .iter()
        .enumerate()
        .map(|(i, s)| json!({"mhz":6000.+1000.*i as f64,"s11_db":s}))
        .collect();
    json!({
        "project":project,"solver":"test-fdtd","version":"1",
        "steps":3000,"grid":[90,98,67],"tail_db":-44.0,"converged":true,
        "samples":samples, "touchstone":"preserve this", "measured":[],
    })
}

#[test]
fn comparison_keeps_the_finer_report_and_uses_the_larger_frequency_tolerance() {
    let coarse = sweep("preview", [-1., -2., -2.5, -2., -1.]);
    let mut fine = sweep("standard", [-1., -2.5, -2.25, -2., -1.]);
    fine["measured"] = json!([{"mhz":7000.0,"s11_db":-120.}]);
    let mut result = compare(&coarse, fine.clone()).unwrap();
    let check = result
        .as_object_mut()
        .unwrap()
        .remove("convergence")
        .unwrap();
    assert_eq!(result, fine);
    assert_eq!(check["coarse_mesh"], "preview");
    assert_eq!(check["fine_mesh"], "standard");
    assert_eq!(check["coarse_samples"], coarse["samples"]);
    assert_eq!(check["coarse_min_mhz"], 8000.);
    assert_eq!(check["fine_min_mhz"], 7000.);
    assert_eq!(check["delta_mhz"], -1000.);
    assert_eq!(check["limit_mhz"], 1000.);
    assert_eq!(check["limit_db"], 0.5);
    assert_eq!(check["max_delta_db"], 0.5);
    assert_eq!(check["mae_db"], 0.15);
    assert_eq!(check["passed"], true);
}

#[test]
fn time_tail_frequency_drift_curve_error_and_edge_minima_are_independent() {
    let coarse = sweep("standard", [-1., -2., -1.75, -1.75, -1.]);
    let mut fine = sweep("fine", [-1., -2., -1.75, -1.75, -1.]);
    fine["tail_db"] = json!(-40.);
    let result = compare(&coarse, fine).unwrap();
    let c = &result["convergence"];
    assert_eq!(c["temporal_ok"], false);
    assert_eq!(c["spatial_ok"], true);
    assert_eq!(c["passed"], false);

    for (db, boundary) in [
        ([-1., -1.75, -1.75, -2., -1.], false),
        ([-1.501, -2., -1.75, -1.75, -1.], false),
        ([-2., -2., -1.75, -1.75, -1.], true),
    ] {
        let result = compare(&coarse, sweep("fine", db)).unwrap();
        let c = &result["convergence"];
        assert_eq!(c["temporal_ok"], true);
        assert_eq!(c["spatial_ok"], false);
        assert_eq!(c["interior_minima"], !boundary);
        assert_eq!(c["passed"], false);
    }
    // Even matching curves cannot establish a minimum at a band edge.
    let db = [-1., -2., -2., -1.75, -2.];
    let result = compare(&sweep("standard", db), sweep("fine", db)).unwrap();
    assert_eq!(result["convergence"]["passed"], false);
}

#[test]
fn rejects_different_inputs_resolutions_and_incomplete_samples() {
    let db = [-1., -2., -3., -2., -1.];
    let a = sweep("standard", db);
    let b = sweep("fine", db);
    assert!(compare(&a, a.clone()).is_err());
    assert!(compare(&b, a.clone()).is_err());
    assert!(compare(&sweep("preview", db), b.clone()).is_err());
    for (path, value) in [
        ("/version", json!("different")),
        ("/project/substrate/er", json!(3.2)),
        ("/samples/1/mhz", json!(7000.5)),
        ("/samples/4/s11_db", Value::Null),
        ("/samples", json!([])),
    ] {
        let mut invalid = b.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        assert!(compare(&a, invalid).is_err(), "{path}");
    }
}

#[test]
fn cli_checks_mesh_selection_before_solving_and_compares_saved_runs() {
    let p: Pcb = serde_json::from_str(include_str!("../examples/patch.emcraft")).unwrap();
    assert!(p.converge().unwrap_err().contains("标准"));
    for name in ["examples/patch.emcraft", "examples/dipole.emcraft"] {
        let out = Command::new(env!("CARGO_BIN_EXE_emcraft"))
            .args(["converge", name])
            .output()
            .unwrap();
        assert!(!out.status.success());
    }
    let dir = std::env::temp_dir().join(format!("emcraft.compare.{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let coarse = dir.join("coarse.json");
    let fine = dir.join("fine.json");
    std::fs::write(
        &coarse,
        sweep("standard", [-1., -2., -3., -1., -1.]).to_string(),
    )
    .unwrap();
    std::fs::write(&fine, sweep("fine", [-1., -2., -2., -4., -1.]).to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_emcraft"))
        .arg("compare")
        .arg(coarse)
        .arg(fine)
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    let c = &result["convergence"];
    assert_eq!(c["limit_mhz"], 1000.);
    assert_eq!(c["delta_mhz"], 1000.);
    assert!((c["max_delta_db"].as_f64().unwrap() - 3.).abs() < 1e-9);
    assert_eq!(c["temporal_ok"], true);
    assert_eq!(c["passed"], false);
    assert_eq!(c["coarse_samples"].as_array().unwrap().len(), 5);
    assert_eq!(result["project"]["mesh"], "fine");
}

#[test]
fn ultra_checks_phase_and_geometry_even_when_db_curves_coincide() {
    let db = [-1., -2., -3., -2., -1.];
    let mut a = sweep("fine", db);
    a["version"] = json!(env!("CARGO_PKG_VERSION"));
    a["solver"] = json!("yee-fdtd-metal-cpml");
    a["geometry"] = json!({"pass":true});
    for item in a["samples"].as_array_mut().unwrap() {
        item["s11_re"] = json!(10f64.powf(item["s11_db"].as_f64().unwrap() / 20.));
        item["s11_im"] = json!(0.);
    }
    let mut b = a.clone();
    b["project"]["mesh"] = json!("ultra");
    assert_eq!(
        compare(&a, b.clone()).unwrap()["convergence"]["passed"],
        true
    );
    for (section, counter) in [
        ("geometry", "missing"),
        ("geometry", "disconnected"),
        ("geometry", "shared_nodes"),
        ("geometry", "unresolved_gaps"),
        ("discretization", "subcell_vias"),
    ] {
        let mut inconsistent = b.clone();
        inconsistent[section][counter] = json!(1);
        let c = compare(&a, inconsistent).unwrap();
        assert_eq!(c["convergence"]["passed"], false, "{counter}");
        assert_eq!(c["convergence"]["geometry_ok"], false);
    }
    let mut changed = b.clone();
    changed["samples"][2]["s11_re"] = json!(-a["samples"][2]["s11_re"].as_f64().unwrap());
    let c = compare(&a, changed).unwrap();
    assert_eq!(c["convergence"]["max_delta_db"], 0.);
    assert!(c["convergence"]["max_complex_delta"].as_f64().unwrap() > 1.);
    assert_eq!(c["convergence"]["passed"], false);
    a["geometry"]["pass"] = json!(false);
    let c = compare(&a, b.clone()).unwrap();
    assert_eq!(c["convergence"]["geometry_ok"], false);
    assert_eq!(c["convergence"]["passed"], false);
    b["geometry"] = Value::Null;
    assert!(compare(&a, b.clone()).is_err());
    b["geometry"] = json!({"pass":true});
    b["samples"][0]["s11_im"] = Value::Null;
    assert!(compare(&a, b).is_err());
}

#[test]
fn explicit_failures_in_legacy_reports_cannot_hide_behind_missing_flags() {
    let db = [-1., -2., -3., -2., -1.];
    let mut coarse = sweep("preview", db);
    let fine = sweep("standard", db);
    for count in [json!(1), json!("invalid"), Value::Null] {
        coarse["discretization"]["unresolved_gaps"] = count;
        let result = compare(&coarse, fine.clone()).unwrap();
        assert_eq!(result["convergence"]["geometry_ok"], false);
        assert_eq!(result["convergence"]["passed"], false);
    }
}
