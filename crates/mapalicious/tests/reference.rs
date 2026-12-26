//! Against `fixtures/`, written by the Python.

mod support;

use mapalicious::{Orientation, Projection, TetraRect, lonlat_from_vector, vector_from_lonlat};

/// The rest tetrahedron's corners are four of a cube's, so their positions are
/// known in closed form: longitudes of 45 degrees and its multiples, latitudes
/// of +-atan(1 / sqrt(2)).
#[test]
fn tetrahedron_corners() {
    let corners = support::read_f64("mesh/tetrahedron_vertices.npy");
    assert_eq!(corners.shape, [4, 3]);
    let lat = 0.5f64.sqrt().atan().to_degrees();
    let want = [(45.0, lat), (135.0, -lat), (-135.0, lat), (-45.0, -lat)];
    for (v, (lon, lat)) in corners.data.as_chunks::<3>().0.iter().zip(want) {
        let got = lonlat_from_vector(*v);
        assert!(
            (got.0 - lon).abs() < 1e-13 && (got.1 - lat).abs() < 1e-13,
            "{v:?} gave {got:?}, not ({lon}, {lat})"
        );
        let back = vector_from_lonlat(lon, lat);
        for (b, a) in back.iter().zip(v) {
            assert!((b - a).abs() < 1e-15, "{back:?} != {v:?}");
        }
    }
}

/// The Python's vectors, over the whole sphere, come back from the round trip.
#[test]
fn tetrahedral_fixture_vectors_round_trip() {
    let vectors = support::read_f64("points/tetra-rect_vectors.npy");
    assert_eq!(vectors.shape, [10000, 3]);
    for v in vectors.data.as_chunks::<3>().0 {
        let (lon, lat) = lonlat_from_vector(*v);
        let back = vector_from_lonlat(lon, lat);
        for (b, a) in back.iter().zip(v) {
            assert!((b - a).abs() < 2e-15, "{v:?} came back as {back:?}");
        }
    }
}

/// How far a port may be from the Python: a few times the rounding of one
/// double-precision inverse.
const TOLERANCE: f64 = 3e-15;

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

#[test]
fn tetrahedral_inverse_matches_every_fixture_point() {
    let points = support::read_f64("points/tetra-rect_points.npy");
    let classes = support::read_u8("points/tetra-rect_class.npy");
    let vectors = support::read_f64("points/tetra-rect_vectors.npy");
    assert_eq!(points.shape, [10000, 2]);
    assert_eq!(vectors.shape, [10000, 3]);
    let map = TetraRect::new();
    let mut worst = [0.0f64; 7];
    let points = points.data.as_chunks::<2>().0;
    for ((&[x, y], &class), &want) in points
        .iter()
        .zip(&classes.data)
        .zip(vectors.data.as_chunks::<3>().0)
    {
        let got = map.inverse(x, y).expect("fixture points are on the map");
        let off = distance(got, want);
        assert!(off < TOLERANCE, "({x}, {y}): {got:?} != {want:?}");
        worst[usize::from(class)] = worst[usize::from(class)].max(off);
    }
    // Shown with --nocapture, in the order of the classes in the manifest.
    println!("largest distance by class: {worst:?}");
}

#[test]
fn tetrahedral_oriented_fixtures_match_the_rest_vector_rotated() {
    let points = support::read_f64("points/tetra-rect_points.npy");
    let pick = support::read_i32("points/tetra-rect_oriented_index.npy");
    let quats = support::read_f64("points/tetra-rect_oriented_quaternions.npy");
    let vectors = support::read_f64("points/tetra-rect_oriented_vectors.npy");
    assert_eq!(quats.shape, [5, 4]);
    assert_eq!(vectors.shape, [5, 1000, 3]);
    let map = TetraRect::new();
    let points = points.data.as_chunks::<2>().0;
    let mut worst = 0.0f64;
    for (&[w, x, y, z], wanted) in quats
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .zip(vectors.data.as_chunks::<3>().0.chunks(1000))
    {
        let turn = Orientation::new(w, x, y, z).expect("a unit quaternion");
        for (&index, &want) in pick.data.iter().zip(wanted) {
            let [px, py] = points[usize::try_from(index).unwrap()];
            let got = turn.rotate(map.inverse(px, py).unwrap());
            let off = distance(got, want);
            assert!(off < TOLERANCE, "({px}, {py}): {got:?} != {want:?}");
            worst = worst.max(off);
        }
    }
    println!("largest distance, oriented: {worst}");
}
