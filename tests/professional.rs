//! Synthetic references exercise the gate only. They are never evidence
//! for the benchmark, which uses archived independent sweeps.
use emcraft::{
    Project,
    assessment::assess,
    pcb::{Pcb, Precision},
};
use serde_json::{Value, json};
use std::sync::OnceLock;

fn board() -> Pcb {
    serde_json::from_str(include_str!("../examples/patch.emcraft")).unwrap()
}

fn wire() -> Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let p: Project = serde_json::from_str(include_str!("../examples/dipole.emcraft")).unwrap();
        json!(p.solve().unwrap())
    })
    .clone()
}

fn measured(r: &Value) -> Value {
    let t = &r["target"];
    let samples: Vec<Value> = r["samples"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| json!({"mhz":s["mhz"], "s11_db":s["s11_db"]}))
        .collect();
    json!({"format":"emcraft-reference/1","kind":"measurement","name":"synthetic gate test",
       "z0_ohm":50,"plane":"board","conditions_matched":true,"same_mode":true,"samples":samples,
       "radiation":{"mhz":t["mhz"],"peak_gain_dbi":t["directivity_dbi"],"efficiency_pct":100,
          "pattern":{"theta_deg":(0..=180).collect::<Vec<_>>(),"phi_deg":[0],"normalized_power":t["normalized_power"]}}})
}

fn check(r: &Value, reference: &Value) -> Result<Value, String> {
    assess(r, Some(&serde_json::to_vec(reference).unwrap()))
}

#[test]
fn controls_are_optional_and_independently_bounded() {
    let mut p = board();
    assert!(json!(p).get("precision").is_none());
    let good = Precision::default();
    assert_eq!(
        good,
        serde_json::from_value::<Precision>(json!({})).unwrap()
    );
    for invalid in [
        json!({"passes":1}),
        json!({"passes":7}),
        json!({"refine_pct":0}),
        json!({"delta_s":0.2}),
        json!({"band_mhz":[6000,6001]}),
        json!({"band_mhz":[5900,7500]}),
    ] {
        p.precision = Some(serde_json::from_value(invalid).unwrap());
        assert!(p.validate().is_err());
    }
    assert!(serde_json::from_value::<Precision>(json!({"target_curve":[] })).is_err());
    p.precision = Some(good);
    assert!(p.validate().is_ok());
    let root = std::env::temp_dir();
    assert!(p.adaptive(Some(&root)).unwrap_err().contains("尚不存在"));
}

#[test]
fn all_seven_and_confirmed_measurement_required() {
    let r = wire();
    let mut m = measured(&r);
    let a = check(&r, &m).unwrap();
    assert_eq!(a["status"], "pass", "{a}");
    assert_eq!(a["items"].as_array().unwrap().len(), 7);
    for (k, v) in [
        ("conditions_matched", json!(false)),
        ("same_mode", json!(false)),
        ("kind", json!("simulation")),
        ("kind", json!("published")),
        ("radiation", Value::Null),
    ] {
        let mut diff = m.clone();
        diff[k] = v;
        assert_eq!(check(&r, &diff).unwrap()["status"], "unverified");
    }
    assert_eq!(assess(&r, None).unwrap()["status"], "unverified");
    let s = assess(&r, Some(r["touchstone"].as_str().unwrap().as_bytes())).unwrap();
    assert_eq!(s["status"], "unverified");
    assert_eq!(s["items"][1]["status"], "pass");
    m["radiation"]["efficiency_pct"] = json!(95.);
    assert_eq!(check(&r, &m).unwrap()["status"], "pass");
    m["radiation"]["efficiency_pct"] = json!(94.9999);
    let a = check(&r, &m).unwrap();
    assert_eq!(a["items"][4]["status"], "fail");
    assert_eq!(a["status"], "fail");
}

#[test]
fn wrong_plane_frequency_or_insufficient_coverage_cannot_pass() {
    let r = wire();
    for (key, val) in [
        ("plane", json!("cable")),
        ("z0_ohm", json!(75)),
        ("format", json!("other")),
    ] {
        let mut m = measured(&r);
        m[key] = val;
        assert!(check(&r, &m).is_err());
    }
    let mut m = measured(&r);
    m["samples"].as_array_mut().unwrap().remove(0);
    assert!(check(&r, &m).unwrap_err().contains("外推"));
    let mut m = measured(&r);
    m["radiation"]["pattern"]["theta_deg"][1] = json!(2);
    assert!(check(&r, &m).is_err());
    let mut m = measured(&r);
    m["radiation"]["mhz"] = json!(999.);
    assert!(check(&r, &m).is_err());
    let mut m = measured(&r);
    for s in m["samples"].as_array_mut().unwrap() {
        s["s11_db"] = json!(-4.0);
    }
    let a = check(&r, &m).unwrap();
    assert_eq!(a["items"][0]["status"], "unverified");
    assert_eq!(a["items"][1]["status"], "fail");
}

#[test]
fn complex_change_and_power_gates_cannot_be_overridden_by_report_flags() {
    let mut r = wire();
    let m = measured(&r);
    r["assessment"] = json!({"status":"pass"});
    r["coarse_gamma"][5] = json!([-0.9, 0.]);
    let a = check(&r, &m).unwrap();
    assert_eq!(a["items"][2]["status"], "fail");
    r["coarse_gamma"] = Value::Null;
    assert_eq!(check(&r, &m).unwrap()["status"], "unverified");
    r["target"]["power_error"] = json!(-0.012);
    assert_eq!(check(&r, &m).unwrap()["items"][6]["status"], "fail");
    r["samples"][0]["s11_im"] = json!(0.);
    assert!(check(&r, &m).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn adaptive_full_wave_keeps_drive_geometry_and_board_plane() {
    use emcraft::pcb::{Coax, Mesh};
    let mut p = board();
    p.precision = Some(Precision {
        passes: 2,
        ..Default::default()
    });
    p.mesh = Mesh::Preview;
    p.port_width_mm = 0.8;
    let r = p.adaptive(None).unwrap();
    let a = &r["adaptive"];
    assert_eq!(a["passes"].as_array().unwrap().len(), 2);
    let c = &r["convergence"];
    assert!(c["max_complex_delta"].is_number());
    for d in 0..2 {
        let span = a["drive_support_mm"][d].as_array().unwrap();
        assert!(
            a["extra_mm"][d]
                .as_array()
                .unwrap()
                .iter()
                .all(|x| x.as_f64().unwrap() < span[0].as_f64().unwrap()
                    || x.as_f64().unwrap() > span.last().unwrap().as_f64().unwrap())
        );
    }
    assert!(r["fields"]["balance"]["residual_pct"].is_number());
    assert_eq!(r["assessment"], assess(&r, None).unwrap());
    p.coax = Some(Coax {
        length_mm: 10.,
        inner_diameter_mm: 0.3,
        shield_inner_diameter_mm: 0.6,
        er: 2.1,
        loss_db_per_m: 1.,
        deembed_mm: 0.,
    });
    let shifted = p.replane(r.clone()).unwrap().unwrap();
    assert_ne!(shifted["samples"], r["samples"]);
    assert_eq!(shifted["assessment"], r["assessment"]);
    assert_eq!(shifted["convergence"]["board"]["passed"], c["passed"]);
    assert_eq!(
        shifted["convergence"]["board"]["max_complex_delta"],
        c["max_complex_delta"]
    );
    let mut corrupt = r.clone();
    corrupt["convergence"]["coarse_tail_db"] = json!(-20.);
    corrupt["convergence"]["passed"] = json!(true);
    assert_eq!(assess(&corrupt, None).unwrap()["numerical_checks"], false);
    let mut corrupt = r.clone();
    corrupt["rf"]["accepted_w"] = json!(0.9);
    assert!(assess(&corrupt, None).is_err());
    let mut corrupt = r.clone();
    corrupt["fields"]["balance"]["volume_w"] = Value::Null;
    assert_eq!(
        assess(&corrupt, None).unwrap()["items"][6]["status"],
        "unverified"
    );
    let mut corrupt = r;
    corrupt["rf"]["board_target"] = Value::Null;
    assert_eq!(assess(&corrupt, None).unwrap()["numerical_checks"], false);
}
