use mapalicious::{lonlat_from_vector, vector_from_lonlat};
use proptest::prelude::*;

fn length(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

proptest! {
    #[test]
    fn every_position_is_a_unit_vector(lon in -720.0..720.0, lat in -90.0..90.0) {
        prop_assert!((length(vector_from_lonlat(lon, lat)) - 1.0).abs() < 1e-15);
    }

    #[test]
    fn a_vector_survives_the_round_trip(
        v in prop::array::uniform3(-1.0..1.0f64),
    ) {
        let n = length(v);
        prop_assume!(n > 1e-6);
        let (lon, lat) = lonlat_from_vector(v);
        prop_assert!((-180.0..=180.0).contains(&lon));
        prop_assert!((-90.0..=90.0).contains(&lat));
        let back = vector_from_lonlat(lon, lat);
        for (b, a) in back.iter().zip(v) {
            prop_assert!((b - a / n).abs() < 1e-14, "{v:?} came back as {back:?}");
        }
    }

    #[test]
    fn nothing_panics(
        v in prop::array::uniform3(prop::num::f64::ANY),
        lon in prop::num::f64::ANY,
        lat in prop::num::f64::ANY,
    ) {
        let _ = lonlat_from_vector(v);
        let _ = vector_from_lonlat(lon, lat);
    }
}
