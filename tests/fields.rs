use emcraft::pcb::{Mesh, Pcb};
use std::process::Command;

fn patch() -> Pcb {
    serde_json::from_str(include_str!("../examples/patch.emcraft")).unwrap()
}

#[test]
fn aligned_planes_and_boundaries_remain_exact_across_mesh_levels() {
    let mut p = patch();
    let mut count = 0;
    for mode in [Mesh::Preview, Mesh::Standard, Mesh::Fine, Mesh::Ultra] {
        p.mesh = mode;
        let plan = p.plan().unwrap();
        let geometry = &plan["geometry"];
        assert_eq!(geometry["pass"], true);
        assert_eq!(geometry["rms_edge_error_mm"], 0.);
        assert_eq!(geometry["max_edge_error_mm"], 0.);
        let size = plan["grid"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_u64().unwrap())
            .product::<u64>();
        assert!(size > count);
        count = size;
    }
}

#[test]
fn field_monitors_require_a_pcb() {
    for action in ["fields", "settle-fields", "radiation"] {
        let out = Command::new(env!("CARGO_BIN_EXE_emcraft"))
            .args([action, "examples/dipole.emcraft"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8(out.stderr).unwrap().contains("PCB"));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn passive_monitors_leave_the_port_unchanged_and_obey_the_power_identities() {
    let p = patch();
    let report = p.fields().unwrap();
    let standalone = p.solve().unwrap();
    assert_eq!(report.touchstone, standalone.touchstone);
    assert!(standalone.fields.is_none());
    let f = report.fields.as_ref().unwrap();
    assert!(f.reliable, "{:?}", f.warnings);
    assert!(f.power_error_pct < 1.);
    assert!(f.radiated_w > 0. && f.radiated_w < f.accepted_w && f.accepted_w < 1.);
    assert!((f.accepted_w + 10f64.powf(report.target.s11_db / 10.) - 1.).abs() < 1e-10);
    assert!(
        (f.peak_gain_dbi - f.peak_directivity_dbi - 10. * (f.efficiency_pct / 100.).log10()).abs()
            < 1e-9
    );
    assert!((f.peak_realized_gain_dbi - f.peak_gain_dbi - 10. * f.accepted_w.log10()).abs() < 1e-9);
    assert!(serde_json::to_value(f).unwrap().get("radiation").is_none());
    let data = serde_json::to_value(report.radiation().unwrap()).unwrap();
    assert_eq!(data["kind"], "radiation");
    assert_eq!(data["fields"].as_array().unwrap().len(), 37 * 72);
    assert_eq!(data["fields"][0]["hz"], 8e9);
    assert_eq!(data["fields"][0]["elevation_deg"], 90.);
    assert_eq!(data["fields"][72]["elevation_deg"], 85.);
    assert_eq!(data["fields"][71]["azimuth_deg"], 355.);
    assert_eq!(f.planes.len(), 2);
    for layer in &f.planes {
        for map in [&layer.e_v_m, &layer.h_a_m, &layer.j_a_m] {
            assert_eq!(map.len(), layer.x_mm.len() * layer.y_mm.len());
            assert!(map.iter().all(|v| v.is_finite() && *v >= 0.));
            assert!(map.iter().any(|v| *v > 0.));
        }
    }
    assert!(f.planes[0].j_a_m.contains(&0.));
    let mut line = p.clone();
    let with_line: Pcb =
        serde_json::from_str(include_str!("../examples/series-load.emcraft")).unwrap();
    line.coax = with_line.coax;
    let old = serde_json::to_value(&report).unwrap();
    let shifted = line.replane(old.clone()).unwrap().unwrap();
    assert_ne!(shifted["target"], old["target"]);
    assert_eq!(shifted["fields"], old["fields"]);
    let mut report = report;
    report.fields.as_mut().unwrap().reliable = false;
    assert!(report.radiation().is_err());
    assert!(standalone.radiation().is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn radiation_requires_a_consistent_incident_wave_when_probes_are_enabled() {
    let mut p = patch();
    p.precision = Some(emcraft::pcb::Precision {
        conformal: false,
        coupled_port: true,
        ..Default::default()
    });
    let mut report = p.fields().unwrap();
    assert!(
        report.radiation().is_ok(),
        "{:?}",
        report.fields.as_ref().unwrap().warnings
    );
    report.rf.as_mut().unwrap().max_independent_s11_delta = 0.002;
    assert!(report.radiation().unwrap_err().contains("S11"));
    report.rf.as_mut().unwrap().max_independent_s11_delta = 0.;
    report.rf.as_mut().unwrap().max_source_residual = 0.01;
    assert!(report.radiation().unwrap_err().contains("入射波"));
}

#[cfg(target_os = "macos")]
#[test]
fn nonuniform_dielectrics_and_resistive_sheets_run_with_active_field_monitors() {
    let p: Pcb = serde_json::from_str(include_str!("../examples/laminated-patch.emcraft")).unwrap();
    let r = p.fields().unwrap();
    let fields = r.fields.as_ref().unwrap();
    assert_eq!(fields.mhz, p.target_mhz);
    assert!(fields.power_error_pct < 1.);
    assert!(fields.radiated_w > 0. && fields.radiated_w < fields.accepted_w);
    assert!(
        fields
            .planes
            .iter()
            .all(|plane| plane.j_a_m.iter().any(|j| *j > 0.))
    );
    let data = serde_json::to_value(&r).unwrap();
    let fab = &data["discretization"]["fabrication"];
    assert_eq!(fab["dielectric_count"], 3);
    for key in ["foil_edges", "normal_edges"] {
        assert!(fab[key].as_u64().unwrap() > 0);
    }
}
