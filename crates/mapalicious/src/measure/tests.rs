//! Against closed formulas on simple projections, the paper's published table,
//! and `tools/reference/measures.py` on the tetrahedral rectangle.

use std::f64::consts::{FRAC_PI_2, LN_2, PI};

use super::*;
use crate::tetra::mesh_support::read_f64;
use crate::{TetraRect, vector_from_lonlat};

/// A projection given by its box, its inverse and its cuts.
struct Plane {
    extent: [f64; 4],
    inverse: fn(f64, f64) -> Option<[f64; 3]>,
    cuts: fn() -> Vec<Vec<(f64, f64)>>,
}

impl Projection for Plane {
    fn extent(&self) -> Extent {
        let [x_min, x_max, y_min, y_max] = self.extent;
        Extent {
            x_min,
            x_max,
            y_min,
            y_max,
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        (self.inverse)(x, y)
    }
}

impl Cuts for Plane {
    fn cuts(&self) -> Vec<Vec<(f64, f64)>> {
        (self.cuts)()
    }
}

/// The vector at a longitude and latitude in radians.
fn globe(lon: f64, lat: f64) -> [f64; 3] {
    vector_from_lonlat(lon.to_degrees(), lat.to_degrees())
}

/// The antimeridian of a map that shows it as its left side.
fn left_side() -> Vec<Vec<(f64, f64)>> {
    vec![vec![(-PI, -FRAC_PI_2), (-PI, FRAC_PI_2)]]
}

const EQUIRECTANGULAR: Plane = Plane {
    extent: [-PI, PI, -FRAC_PI_2, FRAC_PI_2],
    // Carries on over the pole and round the back, as differences there need.
    inverse: |x, y| Some(globe(x, y)),
    cuts: left_side,
};

/// Cut off far enough north and south that what is lost does not show.
const MERCATOR: Plane = Plane {
    extent: [-PI, PI, -10.0, 10.0],
    inverse: |x, y| Some(globe(x, y.sinh().atan())),
    cuts: || vec![vec![(-PI, -10.0), (-PI, 10.0)]],
};

const GALL_PETERS: Plane = Plane {
    extent: [
        -PI / std::f64::consts::SQRT_2,
        PI / std::f64::consts::SQRT_2,
        -std::f64::consts::SQRT_2,
        std::f64::consts::SQRT_2,
    ],
    inverse: |x, y| {
        let lat = (y / std::f64::consts::SQRT_2).clamp(-1.0, 1.0).asin();
        Some(globe(x * std::f64::consts::SQRT_2, lat))
    },
    cuts: || {
        let (x, y) = (PI / std::f64::consts::SQRT_2, std::f64::consts::SQRT_2);
        vec![vec![(-x, -y), (-x, y)]]
    },
};

const SINUSOIDAL: Plane = Plane {
    extent: [-PI, PI, -FRAC_PI_2, FRAC_PI_2],
    inverse: |x, y| {
        // The edge itself is on the map, to within rounding.
        (x.abs() <= PI * y.cos() + 1e-12).then(|| globe((x / y.cos()).clamp(-PI, PI), y))
    },
    // Down one side, in enough straight pieces to follow the curve.
    cuts: || {
        let at = |i: i32| {
            let y = f64::from(i) / 100.0 * FRAC_PI_2;
            (-PI * y.cos(), y)
        };
        vec![(-100..=100).map(at).collect()]
    },
};

/// The vector `far` radians from the point facing the viewer, towards `(x, y)`.
fn azimuthal(x: f64, y: f64, far: f64) -> [f64; 3] {
    let r = x.hypot(y);
    let each = if r > 0.0 { far.sin() / r } else { 0.0 };
    [x * each, y * each, far.cos()]
}

const EQUIDISTANT: Plane = Plane {
    extent: [-PI, PI, -PI, PI],
    inverse: |x, y| {
        let r = x.hypot(y);
        (r <= PI).then(|| azimuthal(x, y, r))
    },
    cuts: Vec::new,
};

const LAMBERT_AZIMUTHAL: Plane = Plane {
    extent: [-2.0, 2.0, -2.0, 2.0],
    inverse: |x, y| {
        let r = x.hypot(y);
        (r <= 2.0).then(|| azimuthal(x, y, 2.0 * (r / 2.0).asin()))
    },
    cuts: Vec::new,
};

/// One hemisphere, stereographic.
const STEREOGRAPHIC: Plane = Plane {
    extent: [-1.0, 1.0, -1.0, 1.0],
    inverse: |x, y| {
        let r = x.hypot(y);
        (r <= 1.0).then(|| azimuthal(x, y, 2.0 * r.atan()))
    },
    cuts: Vec::new,
};

/// The globe as seen from far away, out to 60 degrees from the middle of the view.
const ORTHOGRAPHIC: Plane = Plane {
    extent: [-RIM, RIM, -RIM, RIM],
    inverse: |x, y| {
        let r = x.hypot(y);
        (r <= RIM).then(|| azimuthal(x, y, r.asin()))
    },
    cuts: Vec::new,
};

/// `sin 60` degrees.
const RIM: f64 = 0.866_025_403_784_438_6;

/// Fine enough for three decimals, and quick.
const FAIR: Detail = Detail {
    rows: 300,
    directions: 64,
    pairs: 1 << 18,
};

const COARSE: Detail = Detail {
    rows: 40,
    directions: 16,
    pairs: 1 << 12,
};

#[track_caller]
fn near(got: f64, want: f64, tolerance: f64) {
    assert!((got - want).abs() <= tolerance, "{got} != {want}");
}

/// At a point of the orthographic map `t` radians from the middle of the view:
/// `a / b` is `1 / cos t` and `a b` is `cos t`. A great circle traces an ellipse
/// with `x'' = -x`, from which the mean turning over all directions is
/// `2/pi atanh(sin t)` and the mean change of speed `2/pi t`.
#[test]
fn a_place_of_the_orthographic_map_is_as_the_formulas_say() {
    let turns = directions(1024);
    for (x, y) in [(0.3, 0.0), (0.0, -0.5), (0.36, 0.48), (-0.48, 0.64)] {
        let t = f64::hypot(x, y).min(1.0).asin();
        let (at, got) = local(&ORTHOGRAPHIC, x, y, 1e-4, &turns).unwrap();
        assert_eq!(at.map(f64::to_bits), azimuthal(x, y, t).map(f64::to_bits));
        near(got.area, 1.0 / t.cos(), 1e-7);
        near(got.isotropy, -t.cos().ln(), 1e-7);
        near(got.size, t.cos().ln(), 1e-7);
        near(got.flexion, 2.0 / PI * t.sin().atanh(), 1e-5);
        near(got.skewness, 2.0 / PI * t, 1e-5);
    }
}

/// At latitude `p` of the equirectangular map, with `k = sin p`, a great circle
/// at azimuth `a` turns by `k |sin a| (1 + cos^2 a) / (1 - k^2 cos^2 a)`, and
/// the means over `a` come out in closed form.
#[test]
fn a_place_of_the_equirectangular_map_is_as_the_formulas_say() {
    let turns = directions(2048);
    for (lon, lat) in [(0.3, 0.2_f64), (-2.0, -0.7), (3.0, 1.2), (1.0, 1.45)] {
        let (_, got) = local(&EQUIRECTANGULAR, lon, lat, 1e-4, &turns).unwrap();
        let (lat, k) = (lat.abs(), lat.abs().sin());
        let flexion = 2.0 / PI * ((1.0 + 1.0 / (k * k)) * k.atanh() - 1.0 / k);
        let skewness = 2.0 / PI * (1.0 + k * k) / (k * lat.cos()) * (1.0 - lat * lat.cos() / k);
        near(got.area, lat.cos(), 1e-7);
        near(got.isotropy, -lat.cos().ln(), 1e-7);
        near(got.size, -lat.cos().ln(), 1e-7);
        near(got.flexion, flexion, 1e-4 * flexion);
        near(got.skewness, skewness, 1e-4 * skewness);
    }
}

#[test]
fn a_place_off_the_map_or_folded_flat_is_passed_over() {
    let turns = directions(4);
    // Off it, and too near its edge to take differences.
    assert!(local(&ORTHOGRAPHIC, 0.8, 0.8, 1e-4, &turns).is_none());
    assert!(local(&ORTHOGRAPHIC, 0.999_99, 0.0, 1e-4, &turns).is_none());
    let flat = Plane {
        inverse: |x, _| Some(globe(x, 0.0)),
        ..EQUIRECTANGULAR
    };
    assert!(local(&flat, 0.1, 0.1, 1e-4, &turns).is_none());
}

/// Over the whole equirectangular map `a / b` is `1 / cos` of the latitude,
/// whose sine is uniform over the globe, and great circles turn and change
/// speed by `2/pi` on average. The same holds, one for one, of Mercator's.
#[test]
fn the_cylindrical_maps_have_their_closed_values() {
    let mean_square = 2.0 - 2.0 * LN_2 + LN_2 * LN_2 - PI * PI / 12.0;
    let area = (mean_square - (1.0 - LN_2).powi(2)).sqrt();
    let got = Survey::with(&EQUIRECTANGULAR, FAIR).globe();
    near(got.isotropy, mean_square.sqrt(), 2e-4);
    near(got.area, area, 2e-4);
    near(got.flexion, 2.0 / PI, 1e-3);
    near(got.skewness, 2.0 / PI, 1e-3);
    near(got.cuts, 0.25, 1e-9);

    let got = Survey::with(&MERCATOR, FAIR).globe();
    near(got.isotropy, 0.0, 1e-5);
    near(got.area, 2.0 * area, 1e-3);
    near(got.flexion, 2.0 / PI, 1e-3);
    near(got.skewness, 2.0 / PI, 1e-3);
    // All but the last hundredth of a degree at each pole.
    near(got.cuts, 0.25, 1e-4);

    // Equal areas.
    near(Survey::with(&GALL_PETERS, COARSE).globe().area, 0.0, 1e-5);
}

/// Over the orthographic cap `cos t` is uniform from 1/2 to 1, so the means of
/// the pointwise formulas are closed. The stereographic hemisphere is true in
/// shape, has `A = 2 sqrt(1 - 2 ln^2 2)`, and being conformal turns and changes
/// speed alike, by `1 - 2/pi`.
#[test]
fn the_caps_have_their_closed_values() {
    let isotropy = (2.0 - 2.0 * LN_2 - LN_2 * LN_2).sqrt();
    let area = (1.0 - 2.0 * LN_2 * LN_2).sqrt();
    let flexion = 4.0 / PI * (PI / 3.0 - 0.5 * RIM.atanh());
    let skewness = 4.0 / PI * (RIM - PI / 6.0);
    let got = Survey::with(&ORTHOGRAPHIC, FAIR).globe();
    near(got.isotropy, isotropy, 2e-3);
    near(got.area, area, 2e-3);
    near(got.flexion, flexion, 2e-3);
    near(got.skewness, skewness, 2e-3);

    let got = Survey::with(&STEREOGRAPHIC, FAIR).globe();
    near(got.isotropy, 0.0, 1e-5);
    near(got.area, 2.0 * area, 2e-3);
    near(got.flexion, 1.0 - 2.0 / PI, 1e-3);
    near(got.skewness, 1.0 - 2.0 / PI, 1e-3);
}

/// The places stand for the whole of the map's part of the globe.
#[test]
fn the_places_add_up_to_the_globe() {
    for (map, want, tolerance) in [
        (&EQUIRECTANGULAR, 4.0 * PI, 1e-4),
        (&SINUSOIDAL, 4.0 * PI, 0.01),
        (&ORTHOGRAPHIC, PI, 0.02),
    ] {
        let survey = Survey::with(map, FAIR);
        let area: f64 = survey.places.iter().map(|p| p.local.area).sum();
        near(area, want, tolerance);
    }
}

/// Table 1 of the paper, within its own noise: it comes from 30,000 random
/// points. The equirectangular row is checked below.
#[test]
fn the_published_table_is_reproduced() {
    for (name, map, want) in [
        ("mercator", &MERCATOR, [0.0, 0.84, 0.64, 0.64, 0.440, 0.25]),
        (
            "gall-peters",
            &GALL_PETERS,
            [0.82, 0.0, 0.76, 0.69, 0.390, 0.25],
        ),
        (
            "sinusoidal",
            &SINUSOIDAL,
            [0.94, 0.0, 0.84, 0.68, 0.407, 0.25],
        ),
        (
            "equidistant",
            &EQUIDISTANT,
            [0.87, 0.60, 1.0, 0.57, 0.356, 0.0],
        ),
        // Its skewness is given as 2.1, which is not so: see below.
        (
            "lambert",
            &LAMBERT_AZIMUTHAL,
            [1.4, 0.0, 1.0, f64::NAN, 0.343, 0.0],
        ),
    ] {
        let got = Survey::with(map, FAIR).globe().values();
        for (i, (got, want)) in got.iter().zip(want).enumerate() {
            // Two figures, and three for distances. Skewness is the noisiest.
            let tolerance = match i {
                3 => 0.025,
                4 => 0.006,
                _ if want >= 1.0 => 0.05,
                _ => 0.022,
            };
            assert!(
                want.is_nan() || (got - want).abs() <= tolerance,
                "{name} {i}: {got} {want}"
            );
        }
    }
}

/// On an azimuthal map with `r = g(t)`, `t` from the middle of the view, a great
/// circle's path and its derivatives are exact in polar coordinates. Their means,
/// integrated apart from this code with `scipy.integrate`, are `F = 1` for both
/// maps, `S = 0.648391` for Lambert's and `0.589490` for the equidistant.
#[test]
fn the_azimuthal_maps_have_their_integrated_values() {
    let got = Survey::with(&EQUIDISTANT, FAIR).globe();
    near(got.flexion, 1.0, 3e-3);
    near(got.skewness, 0.589_490, 3e-3);
    // Lambert's stretches without bound at its rim, the hardest case.
    let got = Survey::with(&LAMBERT_AZIMUTHAL, FAIR).globe();
    near(got.flexion, 1.0, 0.025);
    near(got.skewness, 0.648_391, 0.035);
}

/// The paper's equirectangular row is where its noise falls low: the exact
/// skewness is `2/pi = 0.637` against its 0.60. Its flexion, distances and cuts
/// agree.
#[test]
fn the_equirectangular_row_agrees_but_for_its_noise() {
    let got = Survey::with(&EQUIRECTANGULAR, FAIR).globe();
    let [isotropy, area, flexion, skewness, distance, cuts] = Measures::EQUIRECTANGULAR;
    near(got.flexion, flexion, 0.005);
    near(got.distance, distance, 0.002);
    near(got.cuts, cuts, 1e-9);
    near(got.isotropy - isotropy, 0.011, 0.001);
    near(got.area - area, 0.011, 0.001);
    near(got.skewness - skewness, 0.037, 0.001);
}

#[test]
fn the_single_score_is_the_papers() {
    let of = |v: [f64; 6]| Measures {
        isotropy: v[0],
        area: v[1],
        flexion: v[2],
        skewness: v[3],
        distance: v[4],
        cuts: v[5],
    };
    near(of(Measures::EQUIRECTANGULAR).sum(), 6.0, 1e-12);
    // Its best map, the Winkel tripel, and what it gives for it.
    near(
        of([0.49, 0.22, 0.74, 0.34, 0.374, 0.25]).sum(),
        4.5629,
        2e-3,
    );
}

/// At single places, against great circles followed step by step.
#[test]
fn places_of_the_tetrahedral_rectangle_are_as_the_python_walks_them() {
    let map = TetraRect::new();
    let points = read_f64("measures/points.npy");
    let want = read_f64("measures/local.npy");
    assert_eq!(want.shape, [points.shape[0], 5]);
    assert!(points.shape[0] >= 200);
    let turns = directions(256);
    let mut checked = 0;
    for (p, want) in points.data.chunks(2).zip(want.data.chunks(5)) {
        // And one of the random points may be too near the edge to be taken.
        let Some((_, got)) = local(&map, p[0], p[1], 1e-4, &turns) else {
            continue;
        };
        checked += 1;
        let got = [got.area, got.isotropy, got.size, got.flexion, got.skewness];
        // Within a few thousandths of a vertex the map is a cone, flexion runs
        // to hundreds, and what either side's steps make of it differs.
        if to_vertex(p[0], p[1]) < 0.005 {
            continue;
        }
        for (i, (got, want)) in got.iter().zip(want).enumerate() {
            let tolerance = 2e-4 * want.abs().max(1.0);
            assert!((got - want).abs() < tolerance, "{p:?} {i}: {got} {want}");
        }
    }
    assert!(checked >= 236, "{checked}");
}

/// How far a plane point of the tetrahedral rectangle is from the nearest
/// vertex: the middles of the sides, and the two inside it.
fn to_vertex(x: f64, y: f64) -> f64 {
    let wide = 3.0_f64.sqrt();
    let vertices = [
        (0.0, 0.5),
        (wide, 0.5),
        (wide / 2.0, 0.0),
        (wide / 2.0, 1.0),
        (wide / 4.0, 0.25),
        (wide / 4.0, 0.75),
        (0.75 * wide, 0.25),
        (0.75 * wide, 0.75),
    ];
    let each = vertices.into_iter().map(|v| (x - v.0).hypot(y - v.1));
    each.fold(f64::INFINITY, f64::min)
}

#[test]
fn the_grid_has_square_cells_and_at_least_one() {
    let extent = |x_max, y_max| Extent {
        x_min: 0.0,
        x_max,
        y_min: 0.0,
        y_max,
    };
    assert_eq!(columns(extent(3.0_f64.sqrt(), 1.0), 400), 693);
    assert_eq!(columns(extent(2.0, 1.0), 3), 6);
    assert_eq!(columns(extent(1.0, 100.0), 10), 1);
}

#[test]
fn the_directions_split_half_a_turn() {
    let turns = directions(3);
    for (got, degrees) in turns.iter().zip([30.0_f64, 90.0, 150.0]) {
        near(got.0, degrees.to_radians().cos(), 1e-15);
        near(got.1, degrees.to_radians().sin(), 1e-15);
    }
    assert_eq!(turns.len(), 3);
}

/// Roberts' sequence: from the middle, by steps of the powers of `1 / g`, where
/// `g^5 = g + 1`.
#[test]
fn pairs_are_spread_by_the_sequence() {
    assert_eq!(spread(0).map(f64::to_bits), [0.5_f64; 4].map(f64::to_bits));
    let step = spread(1).map(|v| (v - 0.5).rem_euclid(1.0));
    let g = 1.0 / step[0];
    near(g.powi(5), g + 1.0, 1e-12);
    for (axis, s) in (1..).zip(step) {
        near(s, g.powi(-axis), 1e-14);
    }
    near(spread(10)[1], (0.5 + 10.0 * step[1]).fract(), 1e-13);
}

#[test]
fn angles_and_spreads() {
    let x = [1.0, 0.0, 0.0];
    let v = |t: f64| [t.cos(), t.sin() * 0.6, t.sin() * 0.8];
    for t in [0.0, 1e-9, 1.0, 3.0, PI - 1e-9] {
        near(angle(x, v(t)), t, 1e-15);
        near(angle(v(t), x), t, 1e-15);
    }
    // The same with neither vector on an axis.
    let turn = Orientation::new(0.9, 0.3, -0.2, 0.25).unwrap();
    for t in [0.3, 2.0] {
        near(angle(turn.rotate(x), turn.rotate(v(t))), t, 1e-14);
    }
    near(deviation(3.0, 13.0), 2.0, 1e-15);
    // Rounding can leave the mean square a hair short.
    near(deviation(1.0, 1.0 - 1e-16), 0.0, 1e-15);
    let mut mean = Mean::<2>::new();
    assert_eq!(mean.get(), None);
    mean.add(1.0, [2.0, 3.0]);
    mean.add(3.0, [6.0, -1.0]);
    assert_eq!(mean.get(), Some([5.0, 0.0]));
}

/// The northern half of the globe is land.
fn north() -> LandMask {
    LandMask::from_bools(4, 2, &[true, true, true, true, false, false, false, false]).unwrap()
}

#[test]
fn land_that_is_everywhere_is_the_whole_globe() {
    let survey = Survey::with(&TetraRect::new(), COARSE);
    let all = LandMask::from_bools(4, 2, &[true; 8]).unwrap();
    let turns = [
        Orientation::IDENTITY,
        Orientation::new(0.1, -0.7, 0.2, 0.6).unwrap(),
    ];
    let want = survey.globe();
    for got in survey.land(&all, &turns) {
        assert_eq!(got, Some(want));
    }
    let none = LandMask::from_bools(4, 2, &[false; 8]).unwrap();
    assert_eq!(survey.land(&none, &turns), [None, None]);
    near(want.cuts, 0.5, 1e-9);
}

/// The equirectangular map's distortion goes by latitude alone, so over land in
/// the north it is the whole map's, and half its one cut is on land: as much for
/// the land there is as the whole globe has. Turned to put the land round a
/// point of the equator, it is another thing.
#[test]
fn land_is_measured_where_it_is_turned_to() {
    let survey = Survey::with(&EQUIRECTANGULAR, FAIR);
    let whole = survey.globe();
    // A quarter turn that puts the north of the world at longitude 90 of the map.
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let aside = Orientation::new(half, 0.0, 0.0, half).unwrap();
    assert!(aside.rotate(globe(FRAC_PI_2, 0.0))[1] > 0.999);
    // The south to the north: the same by symmetry.
    let over = Orientation::new(0.0, 1.0, 0.0, 0.0).unwrap();
    let got = survey.land(&north(), &[Orientation::IDENTITY, over, aside]);
    let [here, there, side] = [0, 1, 2].map(|i| got[i].unwrap());
    for measured in [here, there] {
        near(measured.isotropy, whole.isotropy, 1e-3);
        near(measured.area, whole.area, 1e-3);
        near(measured.flexion, whole.flexion, 1e-3);
        near(measured.skewness, whole.skewness, 1e-3);
        near(measured.cuts, 0.25, 1e-3);
        // Pairs within one half are nearer, and not drawn as all pairs are.
        assert!((measured.distance - whole.distance).abs() > 0.02);
    }
    // The land now is the eastern half of the map. The sine of the latitude is
    // uniform over it as over the globe, so shapes and sizes are unchanged.
    near(side.isotropy, whole.isotropy, 1e-3);
    near(side.area, whole.area, 1e-3);
}

/// All of a cut on land, and none of it, from the same half of the world.
#[test]
fn cuts_count_only_on_land() {
    let survey = Survey::with(&EQUIRECTANGULAR, COARSE);
    // Turn the world a quarter about the pole, and the land is the eastern or
    // western half of the map.
    let half = LandMask::from_bools(2, 1, &[true, false]).unwrap();
    let quarter = |sign: f64| {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        Orientation::new(h, 0.0, sign * h, 0.0).unwrap()
    };
    let cuts: Vec<f64> = survey
        .land(&half, &[quarter(1.0), quarter(-1.0)])
        .into_iter()
        .map(|m| m.unwrap().cuts)
        .collect();
    // The whole cut, pi long, on half the globe; and none.
    near(cuts[0].max(cuts[1]), 0.5, 1e-9);
    near(cuts[0].min(cuts[1]), 0.0, 1e-9);
}

#[test]
fn a_place_counts_for_land_only_with_both_ends_of_a_pair() {
    let survey = Survey::with(&EQUIRECTANGULAR, COARSE);
    // No pair has both ends on a speck that places do find.
    let few = Survey {
        pairs: Vec::new(),
        ..survey.clone()
    };
    assert_eq!(few.land(&north(), &[Orientation::IDENTITY]), [None]);
}

#[test]
fn the_default_detail_is_what_the_accuracy_was_measured_at() {
    let want = Detail {
        rows: 400,
        directions: 64,
        pairs: 1 << 20,
    };
    assert_eq!(Detail::default(), want);
}

#[cfg(feature = "rayon")]
#[test]
fn the_threads_do_not_change_the_answer() {
    let on = |threads| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let survey = Survey::with(&TetraRect::new(), COARSE);
            let turns = [Orientation::IDENTITY];
            (survey.globe(), survey.land(&north(), &turns))
        })
    };
    assert_eq!(on(1), on(7));
}

/// A place is passed over if the map ends within 16 steps of it on any side.
#[test]
fn a_place_must_be_clear_of_every_edge() {
    let square = Plane {
        inverse: |x, y| (x.abs() <= 1.0 && y.abs() <= 1.0).then(|| globe(x, y)),
        ..EQUIRECTANGULAR
    };
    // 16 steps of 1/64 are a quarter.
    let clear_at = |x, y| clear(&square, x, y, 1.0 / 64.0);
    assert!(clear_at(0.0, 0.0) && clear_at(0.75, -0.75) && clear_at(-0.75, 0.75));
    for (x, y) in [(0.8, 0.0), (-0.8, 0.0), (0.0, 0.8), (0.0, -0.8)] {
        assert!(!clear_at(x, y), "{x} {y}");
    }
}

/// A line of a cut is measured in about the same number of pieces however many
/// corners it is given by.
#[test]
fn a_cuts_pieces_are_shared_among_its_stretches() {
    let detail = Detail {
        rows: 4,
        directions: 1,
        pairs: 16,
    };
    for (cuts, want) in [
        (
            (|| vec![vec![(0.0, 0.0), (1.0, 0.0)]]) as fn() -> Vec<Vec<(f64, f64)>>,
            2000,
        ),
        // Two thousand over three stretches, rounded up.
        (|| vec![vec![(0.0, 0.0); 4]], 3 * 667),
        (|| vec![vec![(0.0, 0.0); 2001]], 2000),
        (|| vec![vec![(0.0, 0.0); 2]; 2], 4000),
    ] {
        let map = Plane {
            cuts,
            ..EQUIRECTANGULAR
        };
        assert_eq!(Survey::with(&map, detail).cuts.len(), want);
    }
}

/// Longitudes run twice as fast east of the middle, so that the map bends
/// along it and nowhere else.
struct Kinked(bool);

impl Projection for Kinked {
    fn extent(&self) -> Extent {
        Extent {
            x_min: -1.0,
            x_max: 1.0,
            y_min: -1.0,
            y_max: 1.0,
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        Some(globe(if x < 0.0 { x } else { 2.0 * x }, y))
    }
}

impl Cuts for Kinked {
    fn cuts(&self) -> Vec<Vec<(f64, f64)>> {
        Vec::new()
    }

    /// The fold along the middle, if told of, and a side of the box.
    fn seams(&self) -> Vec<Seam> {
        let seam = |x, folded| Seam {
            ends: [(x, -1.0), (x, 1.0)],
            folded,
        };
        if self.0 {
            vec![seam(0.0, true), seam(1.0, false)]
        } else {
            Vec::new()
        }
    }
}

/// [`Kinked`] turned an eighth of a turn, so that its fold runs aslant.
struct Slanted;

impl Projection for Slanted {
    fn extent(&self) -> Extent {
        Kinked(true).extent()
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let half = std::f64::consts::FRAC_1_SQRT_2;
        Kinked(true).inverse((x - y) * half, (x + y) * half)
    }
}

/// What the fold adds, integrated afresh: at latitude `lat` a walker heading
/// `a` from north goes `(sin a / (k cos lat), cos a)` on the plane, `k` being 1
/// west of the fold and 2 east of it.
fn kink() -> (f64, f64) {
    let n = 2000;
    let (mut flexion, mut skewness) = (0.0, 0.0);
    for i in 0..n {
        let lat = (f64::from(i) + 0.5) / f64::from(n) * 2.0 - 1.0;
        for j in 0..n {
            let a = (f64::from(j) + 0.5) / f64::from(n) * PI;
            let west = (a.sin() / lat.cos(), a.cos());
            let east = (west.0 / 2.0, west.1);
            let turned = (west.1.atan2(west.0) - east.1.atan2(east.0)).abs();
            let each = a.sin() * 2.0 / f64::from(n) / f64::from(n) / (4.0 * PI);
            flexion += each * turned;
            skewness += each * (east.0.hypot(east.1) / west.0.hypot(west.1)).ln().abs();
        }
    }
    (flexion, skewness)
}

#[test]
fn a_fold_adds_the_turns_and_changes_of_speed_of_those_who_cross_it() {
    let (flexion, skewness) = kink();
    let detail = Detail {
        rows: 40,
        directions: 256,
        pairs: 1 << 8,
    };
    let folds = folds_of(&Kinked(true), &Kinked(true).seams(), detail, 1e-5);
    assert_eq!(folds.len(), 500);
    let got: f64 = folds.iter().map(|f| f.flexion).sum();
    assert!((got - flexion).abs() < 1e-4 * flexion, "{got} {flexion}");
    let got: f64 = folds.iter().map(|f| f.skewness).sum();
    assert!((got - skewness).abs() < 1e-4 * skewness, "{got} {skewness}");
    // The pieces lie along the fold, which is the meridian of 0.
    for (i, fold) in folds.iter().enumerate() {
        let lat = (f64::from(u16::try_from(i).unwrap()) + 0.5) / 250.0 - 1.0;
        let off = angle(fold.at, globe(0.0, lat));
        assert!(off < 1e-14, "{i}: {off:e}");
    }

    // Over the whole patch of the globe, 3 radians by 2, and over half of it.
    let walked = 4.0 * PI / (6.0 * 1f64.sin());
    let with = Survey::with(&Kinked(true), detail);
    let without = Survey::with(&Kinked(false), detail);
    let added = |got: Measures, base: Measures| {
        let f = got.flexion - base.flexion;
        let s = got.skewness - base.skewness;
        assert!(
            (f - flexion * walked).abs() < 2e-3,
            "{f} {}",
            flexion * walked
        );
        assert!(
            (s - skewness * walked).abs() < 2e-3,
            "{s} {}",
            skewness * walked
        );
    };
    added(with.globe(), without.globe());
    let north: Vec<bool> = (0..64 * 32).map(|i| i < 64 * 16).collect();
    let mask = LandMask::from_bools(64, 32, &north).unwrap();
    let land = |survey: &Survey| survey.land(&mask, &[Orientation::IDENTITY])[0].unwrap();
    added(land(&with), land(&without));
}

#[test]
fn a_fold_is_met_from_either_side_whichever_way_it_runs() {
    let (flexion, skewness) = kink();
    let detail = Detail {
        rows: 40,
        directions: 256,
        pairs: 1 << 8,
    };
    let end = std::f64::consts::FRAC_1_SQRT_2;
    let seam = Seam {
        ends: [(-end, -end), (end, end)],
        folded: true,
    };
    let folds = folds_of(&Slanted, &[seam], detail, 1e-5);
    assert_eq!(folds.len(), 500);
    let got: f64 = folds.iter().map(|f| f.flexion).sum();
    assert!((got - flexion).abs() < 1e-4 * flexion, "{got} {flexion}");
    let got: f64 = folds.iter().map(|f| f.skewness).sum();
    assert!((got - skewness).abs() < 1e-4 * skewness, "{got} {skewness}");
}

/// Columns 2 `h` from the seam reach it with their differences and no further.
#[test]
fn places_two_steps_from_a_seam_are_kept() {
    let detail = Detail {
        rows: 4,
        directions: 8,
        pairs: 1 << 8,
    };
    // Four columns, at a quarter and three quarters either side.
    let map = Kinked(true);
    assert_eq!(places_of(&map, &map.seams(), detail, 0.125).len(), 16);
}

/// An odd number of columns puts one right on the fold, where differences would
/// be no derivatives.
#[test]
fn places_on_a_seam_are_passed_over() {
    let detail = Detail {
        rows: 41,
        directions: 8,
        pairs: 1 << 8,
    };
    let h = 2e-5;
    let all = places_of(&Kinked(false), &Kinked(false).seams(), detail, h);
    let some = places_of(&Kinked(true), &Kinked(true).seams(), detail, h);
    assert_eq!(all.len() - some.len(), 41);
    assert!(some.iter().all(|p| p.local.flexion < 5.0));
}

#[test]
fn a_points_distance_from_a_stretch_of_the_plane() {
    let stretch = [(1.0, 1.0), (4.0, 5.0)];
    for (point, want) in [
        ((1.0, 1.0), 0.0),
        // Three fifths of the way along, and 5 to one side.
        ((-1.2, 6.4), 5.0),
        ((6.8, 0.4), 5.0),
        // Past either end.
        ((-2.0, -3.0), 5.0),
        ((7.0, 9.0), 5.0),
    ] {
        let got = from_segment(point, stretch);
        assert!((got - want).abs() < 1e-14, "{point:?}: {got}");
    }
}
