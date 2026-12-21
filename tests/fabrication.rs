use emcraft::pcb::{Copper, Fabrication, Mesh, Pcb};

fn pcb() -> Pcb {
    serde_json::from_str(include_str!("../examples/laminated-patch.emcraft")).unwrap()
}

#[test]
fn finite_sheet_has_dc_and_skin_limits() {
    let mut copper = Copper {
        thickness_um: 35.,
        conductivity_s_m: 58e6,
    };
    let (skin, rs) = copper.surface(2450.);
    assert!((skin - 1.33512858).abs() < 1e-7);
    assert!((rs - 0.012913647).abs() < 1e-8);
    copper.thickness_um = 0.1;
    copper.conductivity_s_m = 1e3;
    let (skin, rs) = copper.surface(100.);
    assert!(skin > 100.);
    assert!((rs - 1e4).abs() < 1e-6);
    copper.thickness_um = skin;
    let (_, rs) = copper.surface(100.);
    // Direct complex expression Z = Z_inf coth(gamma t) at t / delta = 1.
    let z = num_complex::Complex64::new(1., 1.);
    let expected = (z / z.tanh()).re / (skin * 1e-6 * copper.conductivity_s_m);
    assert!((rs - expected).abs() < 1e-12);
}

#[test]
fn optional_schema_is_backward_compatible_and_project_round_trips() {
    let legacy: Pcb = serde_json::from_str(include_str!("../examples/patch.emcraft")).unwrap();
    assert!(legacy.fabrication.is_none());
    assert!(
        serde_json::to_value(&legacy)
            .unwrap()
            .get("fabrication")
            .is_none()
    );
    let mut p = pcb();
    let json = serde_json::to_string(&p).unwrap();
    assert_eq!(p, serde_json::from_str(&json).unwrap());
    let plan = p.plan().unwrap();
    let f = &plan["discretization"]["fabrication"];
    assert_eq!(f["dielectric_count"], 3);
    assert_eq!(f["center_mhz"], 8000.);
    assert!(f["foil_edges"].as_u64().unwrap() > 0 && f["normal_edges"].as_u64().unwrap() > 0);
    p.fabrication = None;
    let bare = p.plan().unwrap();
    for key in ["grid", "step_ps", "min_cell_mm", "geometry"] {
        assert_eq!(plan[key], bare[key]);
    }
    assert!(bare["discretization"].get("fabrication").is_none());
}

#[test]
fn incompatible_layers_and_materials_are_rejected() {
    let mut p = pcb();
    let f = p.fabrication.clone().unwrap();
    let bad = |fix: fn(&mut Fabrication)| {
        let mut x = f.clone();
        fix(&mut x);
        Some(x)
    };
    for invalid in [
        bad(|f| f.dielectrics[0].thickness_mm += 0.001),
        bad(|f| f.dielectrics[0].er = f64::NAN),
        bad(|f| f.dielectrics[1].loss_tangent = -0.01),
        bad(|f| f.copper.as_mut().unwrap().conductivity_s_m = 0.),
        bad(|f| f.top_mask.as_mut().unwrap().thickness_um = 0.),
        bad(|f| f.bottom_mask.as_mut().unwrap().er = 0.),
    ] {
        p.fabrication = invalid;
        assert!(p.validate().is_err());
    }
    p.fabrication = Some(f);
    p.substrate.reference_depth_mm = 0.1;
    p.fabrication
        .as_mut()
        .unwrap()
        .copper
        .as_mut()
        .unwrap()
        .thickness_um = 100.;
    assert!(p.validate().is_err());
}

#[test]
fn dielectric_contact_above_mask_is_checked() {
    let mut p: Pcb =
        serde_json::from_str(include_str!("../examples/loaded-patch.emcraft")).unwrap();
    p.fabrication = pcb().fabrication;
    p.environment.truncate(1);
    assert!(p.validate().is_ok());
    p.environment[0].bounds_mm[2] = 0.;
    assert!(p.validate().is_err());
    p.fabrication.as_mut().unwrap().top_mask = None;
    p.validate().unwrap();
}

#[test]
fn ultra_uses_four_reference_cells_without_resolving_micron_thickness() {
    let mut p = pcb();
    p.mesh = Mesh::Ultra;
    let plan = p.plan().unwrap();
    assert_eq!(plan["discretization"]["xy_pitch_mm"], 0.115);
    assert_eq!(plan["min_cell_mm"][2], 0.25);
}
