use super::*;
use crate::pcb::mesh::nearest;
use std::collections::HashSet;

fn board(case: &str) -> Pcb {
    let mut p: Pcb = serde_json::from_str(case).unwrap();
    p.precision.get_or_insert_with(Precision::default).passes = 6;
    p
}

// No field energy, solver, external reference or programmatic intervention.
// Re-run the same proposal and validation used after a live solve.
fn repair(p: &Pcb) -> Grid {
    let settings = p.precision.as_ref().unwrap();
    let mut grid = Grid::new(p).unwrap();
    let drive = grid.drive_support();
    let mut lines = Lines::default();
    assert!(!grid.risks().clear());
    for _ in 1..settings.passes {
        let plan = grid.repair_plan(p, settings.refine_pct);
        let (next, extra) = next_grid(p, &plan, &drive, &lines, &Lines::default()).unwrap();
        for d in 0..2 {
            assert!(extra[d].len() - lines[d].len() <= plan.budget[d]);
            for &x in &lines[d] {
                assert!(extra[d].contains(&x));
            }
        }
        assert_eq!(drive, next.drive_support());
        assert!(!next.risks().worsens(grid.risks()));
        if next.risks().clear() {
            assert!(crate::pcb::Geometry::audit(p, &next).pass);
            return next;
        }
        grid = next;
        lines = extra;
    }
    panic!("{} remains unresolved: {:?}", p.name, grid.risks());
}

fn node(g: &Grid, x: f64, y: f64, z: f64) -> usize {
    (nearest(&g.axes[2], z) * g.axes[1].len() + nearest(&g.axes[1], y)) * g.axes[0].len()
        + nearest(&g.axes[0], x)
}

// Independent of the polygon fragment counters. Walk the actual metal
// graph in all three dimensions, including barrels and shorting posts.
fn reachable(g: &Grid, start: usize) -> HashSet<usize> {
    let mut seen = HashSet::new();
    let mut todo = vec![start];
    let nx = g.axes[0].len();
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        for (d, step) in [1, nx, nx * g.axes[1].len()].into_iter().enumerate() {
            if g.is_metal(i, d) {
                todo.push(i + step)
            }
            if g.is_metal(i - step, d) {
                todo.push(i - step)
            }
        }
    }
    seen
}

#[test]
fn narrow_neck_reconnects_metal_without_touching_patch() {
    let p = board(include_str!("../../../tests/topology/neck.emcraft"));
    let initial = Grid::new(&p).unwrap();
    assert_eq!(initial.risks().disconnected, 1);
    let connected =
        |g: &Grid| reachable(g, node(g, 13.32, 4., 0.)).contains(&node(g, 15.2, 4., 0.));
    assert!(!connected(&initial));
    let g = repair(&p);
    assert!(connected(&g));
    assert!(!reachable(&g, node(&g, 13.32, 4., 0.)).contains(&node(&g, 6., 8., 0.)));
}

#[test]
fn small_island_returns_as_an_independent_conductor() {
    let p = board(include_str!("../../../tests/topology/island.emcraft"));
    assert_eq!(Grid::new(&p).unwrap().risks().missing, 1);
    let g = repair(&p);
    let island = reachable(&g, node(&g, 13.22, 3.90, 0.));
    assert!(island.len() >= 2);
    assert!(!island.contains(&node(&g, 6., 8., 0.)));
}

#[test]
fn blind_via_is_no_longer_forced_to_a_remote_grid_node() {
    let p = board(include_str!("../../../tests/topology/via.emcraft"));
    let [x, y, d, from, to] = *p.vias_mm.last().unwrap();
    assert_eq!(Grid::new(&p).unwrap().risks().subcell_vias, 1);
    let g = repair(&p);
    let dx = g.axes[0][nearest(&g.axes[0], x)] - x;
    let dy = g.axes[1][nearest(&g.axes[1], y)] - y;
    assert!(dx.hypot(dy) <= d / 2.);
    let start = node(&g, x, y, -from);
    assert!(g.is_metal(start - g.axes[0].len() * g.axes[1].len(), 2));
    let shield = reachable(&g, start);
    assert!(shield.contains(&node(&g, x, y, -to)));
    assert!(!shield.contains(&node(&g, 6., 8., 0.)));
}

#[test]
fn oblique_hole_retains_a_gap_on_each_scanline() {
    let mut p = board(include_str!("../../../tests/topology/slot.emcraft"));
    // Translate the slot away from the drive. The unmodified version below
    // deliberately demonstrates an irreducible conflict with that support.
    for pt in &mut p.layers[0].polygons[0].holes[0] {
        pt[0] += 1.;
    }
    assert!(Grid::new(&p).unwrap().risks().unresolved_gaps > 0);
    let g = repair(&p);
    for &x in g.axes[0].iter().filter(|&&x| x > 7. && x < 12.) {
        let lo = 3.85 + (x - 7.) / 5.;
        let a = node(&g, x, lo, 0.);
        let b = node(&g, x, lo + 0.17, 0.);
        assert!((a..b).step_by(g.axes[0].len()).any(|i| !g.is_metal(i, 1)));
    }
}

#[test]
fn distinct_sloping_foils_no_longer_share_a_yee_node() {
    let p = board(include_str!("../../../tests/topology/separation.emcraft"));
    let g = Grid::new(&p).unwrap();
    assert_eq!(g.risks().shared_nodes, 1);
    let connected =
        |g: &Grid| reachable(g, node(g, 14., 3.6, 0.)).contains(&node(g, 14., 4.96, 0.));
    assert!(connected(&g));
    assert!(!connected(&repair(&p)));
}

#[test]
fn never_split_the_feed_for_a_bad_island() {
    let mut p = board(include_str!("../../../tests/topology/island.emcraft"));
    p.layers[0].polygons[1].outer = vec![[5.83, 7.91], [5.85, 7.91], [5.85, 7.92], [5.83, 7.92]];
    let g = Grid::new(&p).unwrap();
    let plan = g.repair_plan(&p, 6.);
    assert_eq!(plan.before.missing, 1);
    assert!(plan.protected_cells.iter().all(|&n| n > 0));
    let result = next_grid(
        &p,
        &plan,
        &g.drive_support(),
        &Default::default(),
        &Default::default(),
    );
    assert!(result.err().unwrap().contains("馈电横截面"));
}

#[test]
fn protected_oblique_slot_stays_unverified_after_partial_repair() {
    let p = board(include_str!("../../../tests/topology/slot.emcraft"));
    let mut g = Grid::new(&p).unwrap();
    let drive = g.drive_support();
    let mut lines = Lines::default();
    for count in [10, 4] {
        let plan = g.repair_plan(&p, 6.);
        assert_eq!(plan.before.unresolved_gaps, count);
        (g, lines) = next_grid(&p, &plan, &drive, &lines, &Lines::default()).unwrap();
    }
    let plan = g.repair_plan(&p, 6.);
    assert_eq!(plan.before.unresolved_gaps, 1);
    assert!(!crate::pcb::Geometry::audit(&p, &g).pass);
    assert_eq!(drive, g.drive_support());
    assert!(
        next_grid(&p, &plan, &drive, &lines, &Lines::default())
            .err()
            .unwrap()
            .contains("馈电横截面")
    );
}

#[test]
fn unsuitable_field_marks_do_not_reach_the_next_solve() {
    let p = board(include_str!("../../../examples/loaded-patch.emcraft"));
    let g = Grid::new(&p).unwrap();
    let plan = g.repair_plan(&p, 6.);
    assert!(plan.before.clear());
    let drive = g.drive_support();
    for (x, why) in [
        (drive[0][1], "未产生"),
        ((drive[0][0] + drive[0][1]) * 0.5, "馈电横截面"),
    ] {
        let result = next_grid(
            &p,
            &plan,
            &drive,
            &Default::default(),
            &[vec![x], vec![], vec![]],
        );
        assert!(result.err().unwrap().contains(why));
    }
}

#[test]
fn field_budget_is_shared_without_crowding_geometric_lines() {
    let p = board(include_str!("../../../tests/topology/island.emcraft"));
    let g = Grid::new(&p).unwrap();
    let plan = g.repair_plan(&p, 6.);
    let mut fields = Lines::default();
    for (d, proposed) in plan.proposed_mm.iter().enumerate() {
        let line = proposed[0];
        fields[d] = vec![line, line + 1e-5, 2., 3., 4., 5.];
    }
    let combined = plan.combine(&fields);
    for (d, lines) in combined.iter().enumerate() {
        let geo = &plan.proposed_mm[d];
        assert!(geo.len() < plan.budget[d]);
        assert_eq!(lines.len(), plan.budget[d]);
        assert!(lines.starts_with(geo));
        assert_eq!(lines[geo.len()], 2.);
    }
}
