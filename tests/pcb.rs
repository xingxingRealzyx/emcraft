use emcraft::pcb::{Mesh, Pcb};
use std::process::Command;

fn board() -> Pcb {
    serde_json::from_str(include_str!("../examples/patch.emcraft")).unwrap()
}

#[test]
fn patch_plans_resolve_the_dielectric_and_port() {
    let mut p = board();
    let mut previous = 0u64;
    for (mode, n) in [(Mesh::Preview, 1.), (Mesh::Standard, 2.), (Mesh::Fine, 3.)] {
        p.mesh = mode;
        let spec = p.plan().unwrap();
        let size = spec["grid"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_u64().unwrap())
            .product();
        assert!(size > previous);
        previous = size;
        assert!((spec["min_cell_mm"][2].as_f64().unwrap() - 1. / n).abs() < 1e-10);
        assert!(spec["max_snap_mm"].as_f64().unwrap() < 0.11);
        assert!(spec["steps"].as_u64().unwrap() > 1000);
    }
}

#[test]
fn rejects_invalid_dielectric_ports_and_unresolved_geometry() {
    let p = board();
    let mut a = p.clone();
    a.substrate.reference_depth_mm = 2.;
    assert!(a.plan().is_err());
    a = p.clone();
    a.substrate.loss_tangent = -0.1;
    assert!(a.plan().is_err());
    a = p.clone();
    a.substrate.er = f64::NAN;
    assert!(a.plan().is_err());
    for invalid in [
        Pcb {
            top_mm: vec![],
            ..p.clone()
        },
        Pcb {
            port_mm: [1., 1.],
            ..p.clone()
        },
        Pcb {
            port_mm: [17., 8.],
            ..p.clone()
        },
        Pcb {
            shorts_mm: vec![[0., 0., 0.1]],
            ..p.clone()
        },
        Pcb {
            points: 1,
            ..p.clone()
        },
        Pcb {
            stop_mhz: 21000.,
            ..p.clone()
        },
        Pcb {
            bottom_mm: vec![[0., 0., 24., 36.]],
            ..p.clone()
        },
    ] {
        assert!(invalid.plan().is_err());
    }
    let mut a = p;
    a.top_mm.push([1., 1., 1.001, 1.001]);
    assert!(a.plan().is_err());
}

#[test]
fn cli_validation_preserves_pcb_identity_and_refuses_dipole_tuning() {
    let cmd = |action: &str| {
        Command::new(env!("CARGO_BIN_EXE_emcraft"))
            .args([action, "examples/patch.emcraft"])
            .output()
            .unwrap()
    };
    let checked = cmd("validate");
    assert!(checked.status.success());
    assert_eq!(
        serde_json::from_slice::<Pcb>(&checked.stdout).unwrap(),
        board()
    );
    assert!(!cmd("tune").status.success());
    assert!(cmd("mesh").status.success());
}

#[cfg(target_os = "macos")]
#[test]
fn patch_responds_to_dielectric_and_obeys_passivity() {
    let mut p: Pcb = serde_json::from_str(include_str!("../examples/patch.emcraft")).unwrap();
    let mut dips = Vec::new();
    for er in [4.2, 2.6] {
        p.substrate.er = er;
        let r = p.solve().unwrap();
        assert!(r.converged && r.tail_db < -40.);
        assert_eq!(r.touchstone.lines().count(), p.points + 2);
        assert!(
            r.samples
                .iter()
                .all(|s| s.s11_db < 0. && s.r_ohm > 0. && s.vswr >= 1.)
        );
        let best = &r.samples[r.min_s11_index];
        assert!(best.s11_db < -6.);
        assert!(best.mhz > p.start_mhz && best.mhz < p.stop_mhz);
        println!("er={er} minimum {} MHz {:.2} dB", best.mhz, best.s11_db);
        dips.push(best.mhz);
    }
    assert!(dips[1] > dips[0] + 1000.);
}
