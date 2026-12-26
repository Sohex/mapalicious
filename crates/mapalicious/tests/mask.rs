//! The land mask against `fixtures/`, written by the Python.

mod support;

use mapalicious::LandMask;

#[test]
fn lookup_matches_the_python_half_way_between_pixels_too() {
    for name in ["coarse", "fine"] {
        let land = support::read_u8(&format!("lookup/{name}_mask.npy"));
        let points = support::read_f64(&format!("lookup/{name}_points.npy"));
        let wanted = support::read_u8(&format!("lookup/{name}_land.npy"));
        let &[height, width] = land.shape.as_slice() else {
            panic!("{name}: not a grid");
        };
        let land: Vec<bool> = land.data.iter().map(|&v| v == 1).collect();
        let mask = LandMask::from_bools(width, height, &land).unwrap();
        let points = points.data.as_chunks::<2>().0;
        assert_eq!(points.len(), wanted.data.len());
        assert!(points.len() > 500, "{name}");
        for (&[lon, lat], &want) in points.iter().zip(&wanted.data) {
            assert_eq!(mask.at(lon, lat), want == 1, "{name}: ({lon}, {lat})");
        }
    }
}
