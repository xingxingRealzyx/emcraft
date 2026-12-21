use emcraft::pcb::{Mesh, Pcb};
fn patch() -> Pcb {
    serde_json::from_str(include_str!("../examples/loaded-patch.emcraft")).unwrap()
}

#[test]
fn check_physical_port_contact_not_only_the_center() {
    let mut p = patch();
    p.port_width_mm = 6.;
    assert!(p.plan().unwrap_err().contains("横截面"));
    let mut p = patch();
    p.layers[1].polygons[0].holes.clear();
    assert!(p.plan().unwrap_err().contains("中间导体"));
    let mut p = patch();
    p.vias_mm.push([6.5, 8., 0.4, 0., 1.]);
    assert!(p.plan().unwrap_err().contains("过孔"));
    let mut p = patch();
    p.port_width_mm = 0.;
    assert_eq!(p.plan().unwrap()["discretization"]["port_edges"], 1);
}
#[test]
fn reject_invalid_layer_stacks_or_environment_bounds() {
    let bad: [fn(&mut Pcb); 10] = [
        |p| p.layers[1].name = p.layers[0].name.clone(),
        |p| p.layers[1].depth_mm = 0.02,
        |p| p.layers[0].polygons[0].outer[0][0] = 17.,
        |p| p.layers[0].polygons[0].outer.truncate(2),
        |p| p.vias_mm[0][3] = 0.3,
        |p| p.vias_mm[0][4] = 0.4,
        |p| p.environment[0].bounds_mm[2] = -0.2,
        |p| p.environment[0].bounds_mm[2] = 0.4,
        |p| p.environment[0].er = 0.,
        |p| p.environment[0].loss_tangent = f64::NAN,
    ];
    for (i, edit) in bad.into_iter().enumerate() {
        let mut p = patch();
        edit(&mut p);
        assert!(p.plan().is_err(), "case {i}");
    }
    let mut p = patch();
    p.environment[0].bounds_mm = [-2., -2., -3., 20., 20., -1.];
    p.plan().unwrap();
}
#[test]
fn plan_covers_guarded_patch_and_mixed_project() {
    let mut p = patch();
    p.bottom_mm.push([0., 0., 4., 4.]);
    p.plan().unwrap();
    let mut board: Pcb =
        serde_json::from_str(include_str!("../examples/guarded-patch.emcraft")).unwrap();
    let mut last = f64::INFINITY;
    let mut last_size = 0;
    for mesh in [Mesh::Preview, Mesh::Standard, Mesh::Fine] {
        board.mesh = mesh;
        let plan = board.plan().unwrap();
        let diag = &plan["discretization"];
        assert_eq!(diag["polygon_count"], 6);
        assert_eq!(diag["via_count"], 4);
        let pairs = diag["edge_pairs"].as_u64().unwrap();
        let pitch = diag["xy_pitch_mm"].as_f64().unwrap();
        let size = plan["grid"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_u64().unwrap())
            .product::<u64>();
        // The number of aligned edges can saturate when two presets resolve
        // the same boundaries. Compare the chosen pitch and actual volume.
        assert!(pairs > 0 && pitch < last && size > last_size);
        assert_eq!(diag["collapsed_spans"], 0);
        assert!(diag["slot_edges"].as_u64().unwrap() >= diag["reopened_gaps"].as_u64().unwrap());
        last = pitch;
        last_size = size;
        assert!(diag["port_edges"].as_u64().unwrap() >= 2);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn dielectric_cover_changes_the_response_without_a_mesh_change() {
    let p = patch();
    let mut air = p.clone();
    air.environment[0].er = 1.;
    air.environment[0].loss_tangent = 0.;
    let a = air.solve().unwrap();
    let b = p.solve().unwrap();
    assert_eq!(a.grid, b.grid);
    assert!(a.converged && b.converged);
    for r in [&a, &b] {
        assert!(r.samples.iter().all(|s| s.s11_db <= 0. && s.r_ohm > 0.));
    }
    let f0 = a.samples[a.min_s11_index].mhz;
    let f1 = b.samples[b.min_s11_index].mhz;
    println!("air {f0} MHz, cover {f1} MHz");
    assert!(f0 > f1 && f1 > p.start_mhz && f0 < p.stop_mhz);
}

#[test]
fn self_intersections_nested_holes_and_openings_outside_copper_are_invalid() {
    let mut p = patch();
    p.layers[0].polygons[0].outer = vec![[1., 2.], [9., 12.], [1., 11.], [7., 3.]];
    assert!(p.plan().unwrap_err().contains("相交") || p.plan().unwrap_err().contains("自交"));
    let mut p = patch();
    p.layers[0].polygons[0]
        .holes
        .push(vec![[0., 0.], [0., 1.], [1., 1.], [1., 0.]]);
    assert!(p.plan().unwrap_err().contains("开窗"));
    let mut p = patch();
    p.layers[1].polygons[0]
        .holes
        .push(vec![[5., 5.], [5., 6.], [6., 6.], [6., 5.]]);
    assert!(p.plan().unwrap_err().contains("嵌套"));
    let mut p = patch();
    p.layers[1].polygons[0].holes[0].push([1.75, 1.75]);
    p.environment[1].bounds_mm = [-2., 1., -1., -1., 15., 2.];
    assert!(p.plan().is_ok());
}

#[test]
fn reports_unresolved_copper_and_narrow_slot_locations() {
    use emcraft::pcb::Polygon;
    let mut p = patch();
    // Thin notch in the patch, entirely away from the feed. Neither the
    // slit nor the tiny isolated island should be silently treated as intact.
    p.layers[0].polygons[0]
        .holes
        .push(vec![[8., 7.122], [11., 7.122], [11., 7.123], [8., 7.123]]);
    p.layers[0].polygons.push(Polygon {
        outer: vec![[13., 2.], [13.001, 2.], [13.001, 2.001], [13., 2.001]],
        holes: vec![],
    });
    let plan = p.plan().unwrap();
    let a = &plan["connectivity"][0];
    assert_eq!(a["missing"], serde_json::json!([1]));
    assert_eq!(a["closed_gap_count"], 0);
    let samples = plan["apertures"].as_array().unwrap();
    assert!(!samples.is_empty());
    assert!(samples.iter().all(|s| s["from_mm"][1] == 7.122
        && s["to_mm"][1] == 7.123
        && s["capacitance_ratio"].as_f64().unwrap() > 1.));
    assert!(plan["discretization"]["reopened_gaps"].as_u64().unwrap() > 0);
}
