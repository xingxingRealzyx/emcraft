//! The distributed example is an EMCraft simulation, without measurement data.
use emcraft::pcb::Pcb;
use serde_json::Value;

#[test]
fn desktop_example_reproduces_mesh_and_assessment_at_the_board_plane() {
    let report: Value =
        serde_json::from_str(include_str!("../examples/guarded-patch-report.json")).unwrap();
    let p: Pcb = serde_json::from_str(include_str!("../examples/guarded-patch.emcraft")).unwrap();
    assert_eq!(
        serde_json::from_value::<Pcb>(report["project"].clone()).unwrap(),
        p
    );
    let actual = emcraft::assessment::assess(&report, None).unwrap();
    assert_eq!(actual, report["assessment"]);
    assert_eq!(actual["kind"], "none");
    assert_eq!(actual["matched_measurement"], false);
    assert_eq!(actual["status"], "fail");
    assert!(report.get("measured").is_none());
    assert_eq!(report["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(report["samples"].as_array().unwrap().len(), p.points);
    assert_eq!(report["target"]["mhz"], p.target_mhz);
    let plan = p.plan().unwrap();
    let mesh = Pcb::replay_mesh(&report).unwrap();
    for key in ["grid", "geometry", "discretization"] {
        assert_eq!(mesh[key], report[key], "{key}");
    }
    let passes = report["adaptive"]["passes"].as_array().unwrap();
    assert_eq!(passes.len(), p.precision.as_ref().unwrap().passes);
    assert_eq!(passes[0]["grid"], plan["grid"]);
    assert_eq!(
        passes[passes.len() - 2]["grid"],
        report["convergence"]["coarse_grid"]
    );
    assert_eq!(passes.last().unwrap()["grid"], report["grid"]);
    assert_eq!(report["convergence"]["adaptive"], true);
    assert_eq!(report["convergence"]["temporal_ok"], true);
    assert_eq!(report["convergence"]["passed"], false);
    assert_eq!(
        report["fields"]["planes"].as_array().unwrap().len(),
        p.layers.len()
    );
    let replay = p.replane(report.clone()).unwrap().unwrap();
    assert_eq!(replay["fields"], report["fields"]);
    assert_eq!(replay["convergence"]["passed"], false);
}
