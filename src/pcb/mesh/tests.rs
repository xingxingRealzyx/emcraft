use super::*;
use std::collections::HashSet;
fn axis(p: &Pcb, g: &Grid, d: usize) -> Vec<f64> {
    Scale {
        xy: g.diagnostics.xy_pitch_mm,
        ..Scale::new(p)
    }
    .axis(p, d, &mut Diagnostics::default())
    .unwrap()
}

// Traverse the PEC edges actually sent to Metal, independently of the
// polygon/annulus intersection tests on the continuous source geometry.
fn island(g: &Grid, start: usize) -> HashSet<usize> {
    let mut todo = vec![start];
    let mut seen = HashSet::new();
    while let Some(i) = todo.pop() {
        if seen.insert(i) {
            for (d, offset) in [1, g.cfg.nx as usize].into_iter().enumerate() {
                if g.coeff[i][d] == 0. {
                    todo.push(i + offset);
                }
                if g.coeff[i - offset][d] == 0. {
                    todo.push(i - offset);
                }
            }
        }
    }
    seen
}
#[test]
fn pifa_feed_connects_to_ground_through_the_shorting_post_on_the_grid() {
    let mut p: Pcb = serde_json::from_str(include_str!(
        "../../../tests/professional/openems/pifa/pifa.emcraft"
    ))
    .unwrap();
    for mesh in [Mesh::Standard, Mesh::Fine] {
        p.mesh = mesh;
        let g = Grid::new(&p).unwrap();
        let [x, y] = [0, 1].map(|d| axis(&p, &g, d));
        let plane = x.len() * y.len();
        let feed = g.cfg.port_xy as usize;
        let [u, v, _] = p.shorts_mm[0];
        let post = nearest(&y, v) * x.len() + nearest(&x, u);
        for k in [g.cfg.low, g.cfg.high] {
            let offset = k as usize * plane;
            let net = island(&g, offset + feed);
            assert!((0..g.cfg.count as usize).all(|n| net.contains(&(offset + feed + n))));
            assert!(net.contains(&(offset + post)));
        }
        for k in g.cfg.low..g.cfg.high {
            assert_eq!(g.coeff[k as usize * plane + post][2], 0.);
        }
    }
}

fn loaded_patch() -> Pcb {
    serde_json::from_str(include_str!("../../../examples/loaded-patch.emcraft")).unwrap()
}

#[test]
fn finite_port_preserves_power_normalization_and_integrates_real_cell_lengths() {
    let mut p = loaded_patch();
    for mesh in [Mesh::Preview, Mesh::Standard] {
        p.mesh = mesh;
        let g = Grid::new(&p).unwrap();
        let [x, y, z] = [0, 1, 2].map(|d| axis(&p, &g, d));
        let c = g.cfg;
        let j = c.port_xy as usize / x.len();
        let first = c.port_xy as usize % x.len();
        assert!(g.ports.len() >= 3);
        assert!((g.ports.iter().map(|v| v[1]).sum::<f32>() - 1.).abs() < 1e-6);
        let conductance: f64 = g
            .ports
            .iter()
            .enumerate()
            .map(|(n, v)| {
                let i = first + n;
                let area = (x[i + 1] - x[i - 1]) * (y[j + 1] - y[j - 1]) / 4.;
                2. * area * f64::from(v[0]) / (g.dt * C * ETA * p.substrate.reference_depth_mm)
            })
            .sum();
        assert!((conductance - 1. / p.z0_ohm).abs() < 1e-8);
        let start = x.len() + y.len();
        let integrated: f32 = (c.low..c.high)
            .map(|k| g.axis[2 * (start + k as usize)][3])
            .sum();
        assert!((integrated - 1.).abs() < 1e-6);
        assert_eq!(z[nearest(&z, -0.4)], -0.4);
    }
}

#[test]
fn holes_blind_vias_and_distinct_materials_affect_the_expected_yee_edges() {
    let p = loaded_patch();
    let g = Grid::new(&p).unwrap();
    let [x, y, z] = [0, 1, 2].map(|d| axis(&p, &g, d));
    let index = |a, b, c| (nearest(&z, c) * y.len() + nearest(&y, b)) * x.len() + nearest(&x, a);
    let ring = index(1., 8., -0.4);
    let window = index(8., 8., -0.4);
    assert_eq!(&g.coeff[ring][..2], &[0.; 2]);
    assert!(g.coeff[window][0] > 0. && g.coeff[window][1] > 0.);
    assert_eq!(g.coeff[index(1., 1., -1.)][2], 0.);
    assert!(g.coeff[index(1., 1., -0.4)][2] > 0.);
    assert_eq!(g.coeff[index(0., 8., 0.)][1], 0.);
    let cover = index(8., 8., 1.);
    let loss = 2.8 * PI * 8. * g.dt * 0.01;
    assert!((f64::from(g.coeff[cover][1]) - 1. / (2.8 + loss)).abs() < 1e-6);
    assert!((f64::from(g.extra_loss[cover][1]) - (2.8 - loss) / (2.8 + loss)).abs() < 1e-6);
    assert!(g.extra_loss[window][1] < g.extra_loss[cover][1]);
    let mut reversed = p.clone();
    for l in &mut reversed.layers {
        for poly in &mut l.polygons {
            poly.outer.reverse();
            for v in &mut poly.holes {
                v.reverse();
            }
        }
    }
    assert_eq!(Grid::new(&reversed).unwrap().coeff, g.coeff);
}

// A geometry-only fixture with a through slit between two otherwise
// disconnected halves of the same sheet. The aperture is oblique to
// neither axis. The port stays on the first half when the board rotates.
fn slotted(horizontal: bool, width: f64) -> Pcb {
    use super::super::Polygon;
    let mut p = loaded_patch();
    p.layers.remove(1);
    p.vias_mm.clear();
    p.environment.clear();
    p.port_mm = [5., 5.];
    let xy = |a, b| if horizontal { [a, b] } else { [b, a] };
    let rect = |y0, y1| Polygon {
        outer: vec![xy(3., y0), xy(13., y0), xy(13., y1), xy(3., y1)],
        holes: vec![],
    };
    p.layers[0].polygons = vec![rect(3., 8. - width / 2.), rect(8. + width / 2., 13.)];
    p
}

#[test]
fn electrically_open_slot_in_both_directions_retains_a_finite_field() {
    for horizontal in [true, false] {
        for width in [0.01, 0.04, 0.08] {
            let p = slotted(horizontal, width);
            let g = Grid::new(&p).unwrap();
            assert!(g.diagnostics.slot_edges > 0);
            let [x, y] = [0, 1].map(|d| axis(&p, &g, d));
            let top = g.cfg.high as usize * x.len() * y.len();
            let id = |a, b| top + nearest(&y, b) * x.len() + nearest(&x, a);
            let first = island(&g, id(5., 5.));
            let other = island(&g, id(10., 10.));
            assert!(first.len() > 10 && other.len() > 10 && first.is_disjoint(&other));
            let (i, j, d) = if horizontal {
                (nearest(&x, 9.), adaptive::cell(&y, 8.), 1)
            } else {
                (adaptive::cell(&x, 8.), nearest(&y, 9.), 0)
            };
            let aperture = g.coeff[top + j * x.len() + i][d];
            let host = g.coeff[id(1., 1.)][d];
            assert!(aperture > 0. && aperture <= host);
            if width == 0.01 {
                assert!(aperture < host)
            }
            let ratio = g
                .apertures
                .iter()
                .find(|s| s.from_mm[1 - d] == [x[i], y[j]][1 - d])
                .unwrap()
                .capacitance_ratio;
            assert!((f64::from(host / aperture) - ratio).abs() < 1e-5);
        }
    }
}

#[test]
fn overlapping_copper_fills_only_the_bridged_part_of_a_gap() {
    let mut p = slotted(true, 0.03);
    p.top_mm = vec![[6., 7., 10., 9.]];
    let g = Grid::new(&p).unwrap();
    let [x, y] = [0, 1].map(|d| axis(&p, &g, d));
    let top = g.cfg.high as usize * x.len() * y.len();
    let id = |a, b| top + nearest(&y, b) * x.len() + nearest(&x, a);
    assert!(island(&g, id(5., 5.)).contains(&id(10., 10.)));
    assert!(
        g.apertures
            .iter()
            .all(|a| !(6.0..10.).contains(&a.from_mm[0]))
    );
    assert!(g.diagnostics.slot_edges > 0);
}

#[test]
fn one_edge_matches_an_independent_discrete_laplace_reference() {
    // Large-domain equivalent widths from a lattice Green-function solution.
    for (height, expected) in [
        (0.5, 0.4977084344),
        (1., 0.3619005781),
        (1.5, 0.2316519597),
        (2., 0.1370594527),
    ] {
        let (width, weak) = adaptive::slot_correction(1., height, 0.8);
        assert!((width - expected).abs() < 0.00015);
        assert_eq!(weak, 1.);
        let (_, small) = adaptive::slot_correction(1., height, 0.05);
        let (_, tiny) = adaptive::slot_correction(1., height, 0.01);
        assert!(tiny > small && small > 1.);
    }
}

#[test]
fn copper_alignment_reduces_offset_without_moving_physical_anchors() {
    let mut board: Pcb =
        serde_json::from_str(include_str!("../../../examples/patch.emcraft")).unwrap();
    board.top_mm = vec![[3.16, 2., 12.27, 14.], [5.88, 1., 9.88, 1.5]];
    board.vias_mm = vec![[10., 1.25, 0.2, 0., 1.]];
    let original: Vec<f64> = (0..=16).map(f64::from).collect();
    let mut nodes = original.clone();
    adaptive::align(&board, 0, 1., &mut nodes);
    // Board edges, point feed and the line through a via are not free to move.
    for i in [0, 6, 10, 16] {
        assert_eq!(nodes[i], original[i]);
    }
    assert!((nodes[3] - 3.16).abs() < 1e-12);
    assert!((nodes[12] - 12.22).abs() < 1e-12);
    assert!(nodes.windows(2).all(|v| v[1] - v[0] >= 0.72));
    assert!(
        nodes
            .iter()
            .zip(original)
            .all(|(a, b)| (a - b).abs() <= 0.22 + 1e-12)
    );
}
