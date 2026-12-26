//! Longitude and latitude, in degrees, to and from vectors. **y is north**, z
//! points at longitude 0 on the equator, and x at longitude 90.

/// The unit vector at a longitude and latitude in degrees.
///
/// Any longitude is accepted and wraps. A latitude beyond +-90 carries on over
/// the pole. At a pole the longitude barely matters: x and z are not exactly
/// zero, only within rounding of it. NaN and infinite arguments give NaNs.
#[must_use]
pub fn vector_from_lonlat(lon_deg: f64, lat_deg: f64) -> [f64; 3] {
    let (sin_lon, cos_lon) = lon_deg.to_radians().sin_cos();
    let (sin_lat, cos_lat) = lat_deg.to_radians().sin_cos();
    [cos_lat * sin_lon, sin_lat, cos_lat * cos_lon]
}

/// The `(longitude, latitude)` in degrees that a vector points at.
///
/// Only the direction counts, so the vector need not be a unit one. Longitude is
/// in -180..=180 (the sign of a zero x picks the end at the antimeridian) and
/// latitude in -90..=90. On the polar axis, where longitude means nothing, it is
/// 0; the zero vector gives `(0, 0)`. A NaN or infinite component gives no
/// meaningful answer.
#[must_use]
pub fn lonlat_from_vector([x, y, z]: [f64; 3]) -> (f64, f64) {
    // Without this, a z of -0.0 would put a pole at longitude 180.
    let lon = if x == 0.0 && z == 0.0 {
        0.0
    } else {
        x.atan2(z)
    };
    // Not asin(y), which loses half the digits near the poles and needs a unit
    // vector.
    let lat = y.atan2(x.hypot(z));
    (lon.to_degrees(), lat.to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF_SQRT_2: f64 = std::f64::consts::FRAC_1_SQRT_2;

    fn assert_vector(got: [f64; 3], want: [f64; 3]) {
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-15, "{got:?} != {want:?}");
        }
    }

    fn assert_lonlat(v: [f64; 3], lon: f64, lat: f64) {
        let got = lonlat_from_vector(v);
        assert!(
            (got.0 - lon).abs() < 1e-13 && (got.1 - lat).abs() < 1e-13,
            "{v:?} gave {got:?}, not ({lon}, {lat})"
        );
    }

    #[test]
    fn axes() {
        for (lon, lat, v) in [
            (0.0, 0.0, [0.0, 0.0, 1.0]),
            (90.0, 0.0, [1.0, 0.0, 0.0]),
            (-90.0, 0.0, [-1.0, 0.0, 0.0]),
            (180.0, 0.0, [0.0, 0.0, -1.0]),
            (0.0, 90.0, [0.0, 1.0, 0.0]),
            (0.0, -90.0, [0.0, -1.0, 0.0]),
        ] {
            assert_vector(vector_from_lonlat(lon, lat), v);
            assert_lonlat(v, lon, lat);
        }
    }

    #[test]
    fn oblique() {
        // cos 60 = 1/2, sin 60 = sqrt(3)/2; longitude 45 splits x and z evenly.
        let v = [HALF_SQRT_2 / 2.0, 3f64.sqrt() / 2.0, HALF_SQRT_2 / 2.0];
        assert_vector(vector_from_lonlat(45.0, 60.0), v);
        assert_lonlat(v, 45.0, 60.0);
    }

    #[test]
    fn longitude_wraps_and_latitude_passes_over_the_pole() {
        assert_vector(vector_from_lonlat(450.0, 0.0), [1.0, 0.0, 0.0]);
        assert_vector(
            vector_from_lonlat(0.0, 135.0),
            [0.0, HALF_SQRT_2, -HALF_SQRT_2],
        );
    }

    #[test]
    #[allow(clippy::float_cmp, reason = "these results are exact by definition")]
    fn pole_and_zero_have_longitude_zero() {
        for x in [0.0, -0.0] {
            for z in [0.0, -0.0] {
                assert_eq!(lonlat_from_vector([x, 2.0, z]), (0.0, 90.0));
                assert_eq!(lonlat_from_vector([x, -2.0, z]), (0.0, -90.0));
                assert_eq!(lonlat_from_vector([x, 0.0, z]), (0.0, 0.0));
            }
        }
    }

    #[test]
    #[allow(clippy::float_cmp, reason = "atan2 is exact at the antimeridian")]
    fn antimeridian_side_follows_the_sign_of_x() {
        assert_eq!(lonlat_from_vector([0.0, 0.0, -1.0]).0, 180.0);
        assert_eq!(lonlat_from_vector([-0.0, 0.0, -1.0]).0, -180.0);
    }

    #[test]
    fn length_does_not_matter() {
        for k in [1e-300, 0.5, 7.0, 1e300] {
            assert_lonlat([k, k * 2f64.sqrt(), k], 45.0, 45.0);
        }
    }

    #[test]
    fn keeps_precision_near_a_pole() {
        // 1e-7 radians from the pole, where asin of the y component is useless.
        let (_, lat) = lonlat_from_vector([1e-7, 1.0, 0.0]);
        assert!((90.0 - lat - 1e-7f64.to_degrees()).abs() < 1e-13, "{lat}");
    }
}
