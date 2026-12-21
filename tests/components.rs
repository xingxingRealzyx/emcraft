use emcraft::pcb::{Component, Pcb, Polygon};

fn load() -> Component {
    Component {
        name: "Z1".into(),
        depth_mm: 0.4,
        a_mm: [3.25, 7.85],
        b_mm: [4.75, 7.85],
        r_ohm: 5.,
        l_nh: 1.2,
        c_pf: 1.5,
    }
}

fn fixture() -> Pcb {
    let mut p: Pcb =
        serde_json::from_str(include_str!("../examples/loaded-patch.emcraft")).unwrap();
    p.components.push(load());
    p
}

fn pads(p: &mut Pcb, ranges: [[f64; 2]; 2], y: [f64; 2]) {
    for [a, b] in ranges {
        p.layers[1].polygons.push(Polygon {
            outer: vec![[a, y[0]], [b, y[0]], [b, y[1]], [a, y[1]]],
            holes: vec![],
        });
    }
}

fn normal() -> Pcb {
    let mut p = fixture();
    pads(&mut p, [[3., 3.5], [4.5, 5.]], [7., 9.]);
    p
}

#[test]
fn jumper_and_rlc_share_the_unchanged_grid_and_work_in_both_directions() {
    let mut p = normal();
    let r = p.plan().unwrap();
    let m = &r["component_mesh"][0];
    assert!(m["edges"].as_u64().unwrap() > 1);
    assert_eq!(m["jumper"], false);
    let c = &mut p.components[0];
    std::mem::swap(&mut c.a_mm, &mut c.b_mm);
    assert_eq!(r, p.plan().unwrap());
    let c = &mut p.components[0];
    c.r_ohm = 0.;
    c.l_nh = 0.;
    c.c_pf = 0.;
    let j = p.plan().unwrap();
    assert_eq!(j["component_mesh"][0]["jumper"], true);
    p.components.clear();
    let bare = p.plan().unwrap();
    for key in ["grid", "steps", "step_ps", "discretization"] {
        assert_eq!(r[key], bare[key]);
        assert_eq!(r[key], j[key]);
    }
}

#[test]
fn components_do_not_cross_a_third_pad_or_overlap() {
    let mut p = normal();
    let mut second = load();
    second.name = "Z2".into();
    p.components.push(second);
    assert!(p.plan().unwrap_err().contains("重叠"));
    p.components.pop();
    p.layers[1].polygons.push(Polygon {
        outer: vec![[3.75, 7.], [4.25, 7.], [4.25, 9.], [3.75, 9.]],
        holes: vec![],
    });
    assert!(p.plan().unwrap_err().contains("间隙"));
}

#[test]
fn moving_to_nearby_row_and_shorting_through_port_are_rejected() {
    let mut p = fixture();
    for y in [[7.80, 7.90], [7.99, 8.8]] {
        pads(&mut p, [[3., 3.5], [4.5, 5.]], y);
    }
    assert!(p.plan().unwrap_err().contains("脱离原焊盘"));
    let mut p = fixture();
    pads(&mut p, [[3., 4.], [8., 9.]], [7., 9.]);
    for r in [0., 50.] {
        p.components[0] = Component {
            a_mm: [3.5, 8.],
            b_mm: [8.5, 8.],
            r_ohm: r,
            l_nh: 0.,
            c_pf: 0.,
            ..load()
        };
        assert!(p.plan().unwrap_err().contains("穿过馈电端口"));
    }
}

#[test]
fn invalid_branch_parameters_and_contacts_are_rejected() {
    for c in [
        Component {
            name: "  ".into(),
            ..load()
        },
        Component {
            a_mm: [3., 7.],
            ..load()
        },
        Component {
            a_mm: [3.8, 7.85],
            ..load()
        },
        Component {
            a_mm: load().b_mm,
            ..load()
        },
        Component {
            depth_mm: 0.3,
            ..load()
        },
        Component {
            l_nh: -1.,
            ..load()
        },
        Component {
            r_ohm: f64::INFINITY,
            ..load()
        },
        Component {
            c_pf: f64::NAN,
            ..load()
        },
        Component {
            c_pf: 1e-64,
            ..load()
        },
    ] {
        let mut p = normal();
        p.components[0] = c;
        assert!(p.plan().is_err());
    }
    let mut p = normal();
    p.components.push(load());
    assert!(p.validate().is_err());
    p.components = vec![load(); 129];
    assert!(p.validate().unwrap_err().contains("128"));
}

#[test]
fn legacy_rectangular_artwork_and_y_branches() {
    let mut p = fixture();
    p.top_mm = vec![[2., 3., 3., 4.], [2., 6., 3., 7.]];
    p.components[0] = Component {
        depth_mm: 0.,
        a_mm: [2.5, 3.5],
        b_mm: [2.5, 6.5],
        ..load()
    };
    let r = p.plan().unwrap();
    let m = &r["component_mesh"][0];
    assert_eq!(m["start_mm"][0], m["end_mm"][0]);
    assert!(m["edges"].as_u64().unwrap() > 1);
}

#[cfg(target_os = "macos")]
#[test]
fn split_patch_load_changes_the_field_and_retains_off_grid_target() {
    let mut p: Pcb = serde_json::from_str(include_str!("../examples/series-load.emcraft")).unwrap();
    let loaded = p.solve().unwrap();
    assert!(loaded.converged);
    let planes = loaded.feed_planes.as_ref().unwrap();
    assert_eq!(loaded.target.mhz, p.target_mhz);
    assert!(loaded.samples.iter().all(|s| s.mhz != p.target_mhz));
    assert_eq!(planes.board_target.mhz, p.target_mhz);
    assert_eq!(planes.connector_target.mhz, p.target_mhz);
    let report = serde_json::to_value(&loaded).unwrap();
    p.coax = None;
    let board = p.replane(report).unwrap().unwrap();
    assert_eq!(
        board["target"],
        serde_json::to_value(&planes.board_target).unwrap()
    );
    let load = &mut p.components[0];
    load.r_ohm = 0.;
    load.l_nh = 0.;
    load.c_pf = 0.;
    let jumper = p.solve().unwrap();
    p.components.clear();
    let bare = p.solve().unwrap();
    assert!(jumper.converged && bare.converged);
    assert_eq!(bare.grid, loaded.grid);
    assert_eq!(jumper.grid, loaded.grid);
    for (left, right) in [
        (&planes.board_samples, &bare.samples),
        (&jumper.samples, &bare.samples),
        (&planes.board_samples, &jumper.samples),
    ] {
        assert!(
            left.iter()
                .zip(right)
                .any(|(a, b)| (a.s11_re - b.s11_re).hypot(a.s11_im - b.s11_im) > 0.01)
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn extended_window_tracks_the_original_undamped_lc_tail() {
    let mut p: Pcb = serde_json::from_str(include_str!("../examples/series-load.emcraft")).unwrap();
    p.coax = None;
    p.substrate.loss_tangent = 0.;
    let c = &mut p.components[0];
    c.r_ohm = 0.;
    c.l_nh = 1.;
    c.c_pf = 0.4;
    let r = p.settle().unwrap();
    let observation = r.observation.as_ref().unwrap();
    let original = p.plan().unwrap();
    assert_eq!(
        observation.nominal_steps,
        original["steps"].as_u64().unwrap() as usize
    );
    assert_eq!(observation.limit_steps, 3 * observation.nominal_steps);
    assert!(r.steps > observation.nominal_steps && r.steps <= observation.limit_steps);
    assert!(observation.nominal_tail_db.unwrap() > -40.);
    assert!(r.converged && r.tail_db < -46.);
    assert_eq!(
        observation.tail_history.last().unwrap(),
        &[r.steps as f64, r.tail_db]
    );
    assert_eq!(
        observation.tail_history[0][1],
        observation.nominal_tail_db.unwrap()
    );
    assert!(r.samples.iter().all(|s| s.s11_db < 0.));
}
