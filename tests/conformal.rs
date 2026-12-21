use emcraft::pcb::{Layer, Pcb, Polygon, Precision};

fn example() -> Pcb {
    serde_json::from_str(include_str!("../examples/patch.emcraft")).unwrap()
}

#[test]
fn aligned_patch_needs_no_contour_correction_and_disabled_is_legacy() {
    let mut p = example();
    let legacy = p.plan().unwrap();
    assert!(legacy["discretization"].get("conformal").is_none());
    p.precision = Some(Precision {
        conformal: false,
        coupled_port: false,
        ..Precision::default()
    });
    assert_eq!(p.plan().unwrap(), legacy);
    p.precision.as_mut().unwrap().conformal = true;
    let plan = p.plan().unwrap();
    let d = &plan["discretization"]["conformal"];
    assert_eq!(d["cut_edges_xyz"], serde_json::json!([0, 0, 0]));
    assert_eq!(d["min_open_fraction"], 1.);
    for key in ["grid", "step_ps", "min_cell_mm", "geometry"] {
        assert_eq!(plan[key], legacy[key]);
    }
}

#[test]
fn reversing_a_curved_aperture_changes_neither_edge_count_nor_grid() {
    let mut p = example();
    p.top_mm.clear();
    let hole: Vec<_> = (0..64)
        .map(|i| {
            let (s, c) = (std::f64::consts::TAU * i as f64 / 64.).sin_cos();
            [9. + 1.6 * c, 8.13 + 1.6 * s]
        })
        .collect();
    p.layers.push(Layer {
        name: "plate".into(),
        depth_mm: 0.,
        polygons: vec![Polygon {
            outer: vec![[2., 2.], [14., 2.], [14., 14.], [2., 14.]],
            holes: vec![hole],
        }],
    });
    let base = p.plan().unwrap();
    p.precision = Some(Precision::default());
    let a = p.plan().unwrap();
    p.layers[0].polygons[0].holes[0].reverse();
    let b = p.plan().unwrap();
    for key in ["grid", "step_ps", "min_cell_mm", "connectivity"] {
        assert_eq!(a[key], b[key]);
        assert_eq!(a[key], base[key]);
    }
    let get = |d: &serde_json::Value| d["discretization"]["conformal"].clone();
    let d = get(&a);
    assert_eq!(d["cut_edges_xyz"], get(&b)["cut_edges_xyz"]);
    assert!(d["cut_edges_xyz"][0].as_u64().unwrap() > 0);
    assert!(d["cut_edges_xyz"][1].as_u64().unwrap() > 0);
    assert!((0.0..1.).contains(&d["min_open_fraction"].as_f64().unwrap()));
}

#[test]
fn finite_copper_and_components_still_have_contacts() {
    let mut p: Pcb =
        serde_json::from_str(include_str!("../examples/loaded-patch.emcraft")).unwrap();
    let laminated: Pcb =
        serde_json::from_str(include_str!("../examples/laminated-patch.emcraft")).unwrap();
    p.fabrication = laminated.fabrication;
    let base = p.plan().unwrap();
    p.precision = Some(Precision::default());
    let plan = p.plan().unwrap();
    assert_eq!(plan["component_mesh"], base["component_mesh"]);
    assert!(
        plan["discretization"]["conformal"]["foil_width_edges"]
            .as_u64()
            .unwrap()
            > 0
    );
}
