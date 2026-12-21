use emcraft::pcb::{Pcb, Polygon};
use serde_json::json;

fn patch() -> Pcb {
    serde_json::from_str(include_str!("../examples/loaded-patch.emcraft")).unwrap()
}

#[test]
fn replay_preserves_oblique_slot_locations_and_wall_references() {
    let mut p = patch();
    p.layers[0].polygons[0]
        .holes
        .push(vec![[6., 7.], [11., 8.], [11., 8.01], [6., 7.01]]);
    let plan = p.plan().unwrap();
    let report = json!({"project":p, "grid":plan["grid"]});
    let mesh = Pcb::replay_mesh(&report).unwrap();
    assert_eq!(mesh["topology"], plan["topology"]);
    assert_eq!(mesh["geometry"]["pass"], false);
    let t = &mesh["topology"];
    assert_eq!(t["omitted_scanlines"], 0);
    let groups = t["unresolved"].as_array().unwrap();
    let mut total = 0;
    for slot in groups {
        let count = slot["scanlines"].as_u64().unwrap();
        assert_eq!(slot["reasons"]["short_or_sloped_wall"], count);
        total += count;
        for (k, wall) in slot["walls"].as_array().unwrap().iter().enumerate() {
            let id = |key: &str| wall[key].as_u64().unwrap() as usize;
            let layer = &p.layers[id("layer")];
            assert_eq!(slot["depth_mm"], layer.depth_mm);
            let poly = &layer.polygons[id("polygon")];
            let ring = match id("ring") {
                0 => &poly.outer,
                n => &poly.holes[n - 1],
            };
            let a = ring[id("edge")];
            let b = ring[(id("edge") + 1) % ring.len()];
            for end in ["first_mm", "last_mm"] {
                let [x, y]: [f64; 2] = serde_json::from_value(slot[end][k].clone()).unwrap();
                let cross = (x - a[0]) * (b[1] - a[1]) - (y - a[1]) * (b[0] - a[0]);
                assert!(cross.abs() <= 2e-8 * (a[0] - b[0]).hypot(a[1] - b[1]));
            }
        }
    }
    assert!(total > 0);
    assert_eq!(mesh["geometry"]["unresolved_gaps"], total);
}

#[test]
fn reject_wrong_or_incomplete_pass() {
    let report = json!({"project":patch(),"grid":[1,2,3]});
    assert!(Pcb::replay_mesh(&report).unwrap_err().contains("尺寸"));
    let report = json!({"project":patch(),"adaptive":{}});
    assert!(Pcb::replay_mesh(&report).unwrap_err().contains("三轴"));
}

#[test]
fn shared_node_keeps_pair_and_extent() {
    let mut p = patch();
    let rect = |x: f64| Polygon {
        outer: vec![[x, 2.], [x + 1., 2.], [x + 1., 3.], [x, 3.]],
        holes: vec![],
    };
    p.layers[0].polygons.extend([rect(12.), rect(13.)]);
    let plan = p.plan().unwrap();
    let layer = &plan["topology"]["layers"][0];
    let contact = layer["shared"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["polygons"] == json!([1, 2]))
        .unwrap();
    assert!(contact["node_count"].as_u64().unwrap() > 1);
    let x = contact["first_node_mm"][0].as_f64().unwrap();
    assert!((x - 13.).abs() < 0.2);
    assert_eq!(contact["bounds_mm"][0][0], contact["bounds_mm"][1][0]);
}

#[test]
fn oblique_hole_separated_by_copper_overlay_keeps_both_local_regions() {
    let mut p = patch();
    p.layers[0].polygons[0]
        .holes
        .push(vec![[6., 7.], [11., 8.], [11., 8.01], [6., 7.01]]);
    p.top_mm.push([8., 7.1, 8.6, 7.9]);
    let plan = p.plan().unwrap();
    let t = &plan["topology"];
    assert_eq!(t["region_count"], 2);
    let mut runs = 0;
    for group in t["unresolved"].as_array().unwrap() {
        if group["axis"] == "y" {
            assert!(group["scanlines"].as_u64().unwrap() > 1);
            assert!(
                group["last_mm"][0][0].as_f64().unwrap() < 8.
                    || group["first_mm"][0][0].as_f64().unwrap() > 8.6
            );
            for wall in group["walls"].as_array().unwrap() {
                assert_eq!(wall["source"], "layers");
                assert_eq!(wall["polygon"], 0);
                assert_eq!(wall["ring"], 1);
            }
            runs += 1;
        }
    }
    assert_eq!(runs, 2);
}

#[test]
fn missing_polygon_preserves_source_extent() {
    let mut p = patch();
    p.layers[0].polygons.push(Polygon {
        outer: vec![[13., 2.], [13.001, 2.], [13.001, 2.001], [13., 2.001]],
        holes: vec![],
    });
    let result = p.plan().unwrap();
    let missing = &result["topology"]["layers"][0]["missing"][0];
    assert_eq!(missing["polygon"], 1);
    assert_eq!(
        missing["source_bounds_mm"],
        json!([[13., 2.], [13.001, 2.001]])
    );
}
