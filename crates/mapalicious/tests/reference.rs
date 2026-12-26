//! Against `fixtures/`, written by the Python.

mod support;

use mapalicious::{lonlat_from_vector, vector_from_lonlat};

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
