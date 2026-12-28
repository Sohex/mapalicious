#![allow(clippy::many_single_char_names, reason = "coordinates")]

use super::*;

/// Whether two faces of a layout lie on one another. They are all cells of one
/// lattice of triangles, so two are either the same cell or have their middles
/// at least a side over the root of 3 apart.
fn overlaps(layout: &Layout) -> bool {
    let middles = layout.map(|face| {
        std::array::from_fn::<f64, 2, _>(|i| (face[0][i] + face[1][i] + face[2][i]) / 3.0)
    });
    (0..20).any(|a| {
        (a + 1..20).any(|b| {
            let [x, y] = [0, 1].map(|i| middles[a][i] - middles[b][i]);
            x.hypot(y) < 0.25
        })
    })
}

/// Whether two sides of faces that the tree does not join lie on one another.
fn abuts(layout: &Layout, parents: &[Option<usize>; 20]) -> bool {
    let middles: Vec<(usize, f64, f64)> = (0..20)
        .flat_map(|f| {
            let c = layout[f];
            [(0, 1), (1, 2), (2, 0)].map(|(i, j)| {
                let x = f64::midpoint(c[i][0], c[j][0]);
                (f, x, f64::midpoint(c[i][1], c[j][1]))
            })
        })
        .collect();
    middles.iter().enumerate().any(|(i, &(f, x, y))| {
        middles[i + 1..].iter().any(|&(g, u, v)| {
            f != g
                && parents[f] != Some(g)
                && parents[g] != Some(f)
                && (x - u).abs() < 0.1
                && (y - v).abs() < 0.1
        })
    })
}

/// The 30 pairs of faces that share a side.
fn pairs() -> Vec<(usize, usize)> {
    (0..20)
        .flat_map(|a| (a + 1..20).map(move |b| (a, b)))
        .filter(|&(a, b)| shared(a, b).is_some())
        .collect()
}

/// Parents from face 0 of the tree of these pairs, if they are one.
fn tree(edges: &[(usize, usize)]) -> Option<[Option<usize>; 20]> {
    let mut parents = [None; 20];
    let mut seen = 1_u32;
    let mut waiting = vec![0];
    while let Some(face) = waiting.pop() {
        for &(a, b) in edges {
            let next = match face {
                _ if a == face => b,
                _ if b == face => a,
                _ => continue,
            };
            if seen & (1 << next) == 0 {
                seen |= 1 << next;
                parents[next] = Some(face);
                waiting.push(next);
            }
        }
    }
    (seen == (1 << 20) - 1).then_some(parents)
}

#[test]
fn faces_on_one_another_would_be_seen() {
    let mut layout = unfold(&tree(&pairs()).unwrap());
    assert!(!overlaps(&layout));
    layout[7] = layout[12];
    assert!(overlaps(&layout));
}

/// Every one of the icosahedron's 5,184,000 unfoldings along its sides, which
/// is how many spanning trees a dodecahedron's graph has, lies flat, and none
/// brings two torn sides together. About a minute in a release build:
///
/// ```sh
/// cargo test --release -p mapalicious --lib every_unfolding -- --ignored
/// ```
#[test]
#[ignore = "about a minute"]
fn every_unfolding_of_the_icosahedron_lies_flat() {
    let pairs = pairs();
    assert_eq!(pairs.len(), 30);
    // The 11 pairs torn, as bits of a number, in rising order.
    let mut torn = (1_u64 << 11) - 1;
    let mut trees = 0_u32;
    while torn < 1 << 30 {
        let edges: Vec<_> = (0..30)
            .filter(|i| torn & (1 << i) == 0)
            .map(|i| pairs[i])
            .collect();
        if let Some(parents) = tree(&edges) {
            trees += 1;
            let layout = unfold(&parents);
            assert!(!overlaps(&layout), "{parents:?}");
            assert!(!abuts(&layout, &parents), "{parents:?}");
        }
        // The next number with as many bits set.
        let low = torn.isolate_lowest_one();
        let up = torn + low;
        torn = up | (((torn ^ up) / low) >> 2);
    }
    assert_eq!(trees, 5_184_000);
}

/// The first faces' third corners, worked out by hand.
#[test]
fn a_face_is_unfolded_on_the_far_side_of_the_shared_one() {
    let high = 3.0_f64.sqrt() / 2.0;
    for (other, sign) in [([0.5, -1.0], 1.0), ([0.5, 1.0], -1.0)] {
        let got = third_corner([0.0, 0.0], [1.0, 0.0], other);
        assert!((got[0] - 0.5).abs() < 1e-15, "{got:?}");
        assert!((got[1] - sign * high).abs() < 1e-15, "{got:?}");
    }
}

/// A side that runs aslant, with the other corner far off and well to one side.
#[test]
fn the_third_corner_is_across_a_sloping_side_from_the_other() {
    let high = 3.0_f64.sqrt() / 2.0;
    for (other, sign) in [([2.5, 3.5], 1.0), ([3.5, 2.5], -1.0)] {
        let got = third_corner([0.0, 0.0], [1.0, 1.0], other);
        assert!((got[0] - (0.5 + sign * high)).abs() < 1e-15, "{got:?}");
        assert!((got[1] - (0.5 - sign * high)).abs() < 1e-15, "{got:?}");
    }
}
