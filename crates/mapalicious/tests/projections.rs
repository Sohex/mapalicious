//! The projections besides the tetrahedral rectangle: their inverses against
//! the Python's points and the forward formulae, their sweeps, pictures and
//! measures.

// Coordinates, vectors and angles have their usual short names.
#![allow(clippy::many_single_char_names)]

mod support;

use std::f64::consts::{FRAC_2_PI, FRAC_PI_2, FRAC_PI_3, PI, SQRT_2};

use mapalicious::{
    Cuts, Detail, Image, LandMask, Method, Orientation, Projection, ProjectionKind, RenderOptions,
    SolveError, Survey, Sweep, render, vector_from_lonlat,
};
use support::{read_f64, read_u8, repo_root};

const FLAT: [ProjectionKind; 4] = [
    ProjectionKind::EqualEarth,
    ProjectionKind::Lambert,
    ProjectionKind::LambertPolar,
    ProjectionKind::WinkelTripel,
];

/// The discs' middle, left and right of the centre.
const DISC: f64 = SQRT_2 * 1.06;

fn json(path: &str) -> serde_json::Value {
    let text = std::fs::read_to_string(repo_root().join(path)).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

/// The forward formulae, written here from the published ones, in radians. The
/// Lambert plates take `(colatitude, azimuth)` from the middle of a disc.
fn winkel(lon: f64, lat: f64) -> (f64, f64) {
    let a = (lat.cos() * (lon / 2.0).cos()).acos();
    let ratio = if a == 0.0 { 1.0 } else { a / a.sin() };
    (
        f64::midpoint(lon * FRAC_2_PI, 2.0 * lat.cos() * (lon / 2.0).sin() * ratio),
        f64::midpoint(lat, lat.sin() * ratio),
    )
}

fn equal_earth(lon: f64, lat: f64) -> (f64, f64) {
    let m = 3f64.sqrt() / 2.0;
    let t = (m * lat.sin()).asin();
    let (a1, a2, a3, a4) = (1.340_264, -0.081_106, 0.000_893, 0.003_796);
    let y = a1 * t + a2 * t.powi(3) + a3 * t.powi(7) + a4 * t.powi(9);
    let dy = a1 + 3.0 * a2 * t.powi(2) + 7.0 * a3 * t.powi(6) + 9.0 * a4 * t.powi(8);
    (lon * t.cos() / (m * dy), y)
}

/// Against the Python's points, turned as its central meridian turns them.
///
/// The Python's own vectors are off by up to 2e-8 near a pole, where it goes
/// through an arcsine, so the allowance grows with the nearness of one. Its
/// Winkel tripel takes points outside the oval that miss by under 1e-4, and it
/// gives the Lambert rims no rounding, so only those may differ in validity.
#[test]
fn the_python_points_are_matched() {
    let manifest = json("fixtures/points/manifest.json");
    for kind in FLAT {
        let name = kind.name();
        let map = kind.build();
        for configuration in ["rest", "turned"] {
            let set = &manifest[name]["configurations"][configuration];
            let extent = map.extent();
            for (got, want) in [extent.x_min, extent.x_max, extent.y_min, extent.y_max]
                .into_iter()
                .zip(set["extent"].as_array().unwrap())
            {
                assert!((got - want.as_f64().unwrap()).abs() < 1e-15, "{name}");
            }
            let turn = Orientation::about_poles(set["lon0"].as_f64().unwrap());
            let file = |what: &str| format!("points/{name}_{configuration}_{what}.npy");
            let points = read_f64(&file("points"));
            let vectors = read_f64(&file("vectors"));
            let valid = read_u8(&file("valid"));
            let class = read_u8(&file("class"));
            let mut compared = 0;
            for (i, xy) in points.data.chunks(2).enumerate() {
                let got = map.inverse(xy[0], xy[1]);
                let class = class.data[i];
                let context = || format!("{name} {configuration} point {i} {xy:?} class {class}");
                // Classes: 1 on the outline, 2 just inside it, 3 just outside.
                match class {
                    2 => assert!(got.is_some(), "{}", context()),
                    3 => assert!(got.is_none(), "{}", context()),
                    _ => {}
                }
                if valid.data[i] == 0 {
                    assert!(got.is_none() || class == 1, "{}", context());
                    continue;
                }
                let Some(got) = got else {
                    assert_eq!(class, 3, "{}", context());
                    continue;
                };
                let want: [f64; 3] = std::array::from_fn(|k| vectors.data[3 * i + k]);
                let from_pole = want[0].hypot(want[2]);
                let allowed = (5e-16 / from_pole).clamp(1e-13, 2e-8);
                let off = distance(turn.rotate(got), want);
                assert!(off < allowed, "{}: off by {off:e}", context());
                compared += 1;
            }
            assert!(compared > 500, "{name} {configuration}: {compared}");
        }
    }
}

/// Places of all kinds put through the forward formulae and back, where the
/// Python reaches 1e-8 and worse.
#[test]
fn the_inverse_undoes_the_forward_formulae() {
    let lats = [
        -89.999_999,
        -89.0,
        -60.0,
        -1e-9,
        0.0,
        1e-7,
        33.0,
        89.0,
        89.999_999,
    ];
    let lons = [
        -179.999_999_999,
        -135.0,
        -1e-9,
        0.0,
        2.0,
        90.0,
        179.999_999_999,
    ];
    for (kind, forward) in [
        (
            ProjectionKind::WinkelTripel,
            winkel as fn(f64, f64) -> (f64, f64),
        ),
        (ProjectionKind::EqualEarth, equal_earth),
    ] {
        let map = kind.build();
        for lat in lats {
            for lon in lons {
                let (x, y) = forward(f64::to_radians(lon), f64::to_radians(lat));
                let got = map.inverse(x, y).unwrap_or_else(|| panic!("{lon} {lat}"));
                let off = distance(got, vector_from_lonlat(lon, lat));
                // Equal Earth's height stops changing towards a pole, as its
                // area is true: a rounding of the height is then a larger one
                // of the latitude, up to 3e-8 at the pole itself.
                let allowed = if kind == ProjectionKind::EqualEarth {
                    4e-15 + (4e-16 / lat.to_radians().cos()).min(3e-8)
                } else {
                    4e-15
                };
                assert!(off < allowed, "{} {lon} {lat}: {off:e}", kind.name());
            }
        }
    }
    // The Lambert plates, from the middle of each disc outwards to its rim.
    for c in [0.0_f64, 1e-12, 1e-7, 0.3, 1.0, FRAC_PI_2 - 1e-9, FRAC_PI_2] {
        for azimuth in [0.0_f64, 0.1, FRAC_PI_2, 2.0, PI, -FRAC_PI_2, -0.7] {
            let r = 2.0 * (c / 2.0).sin();
            let (across, up) = (r * azimuth.sin(), r * azimuth.cos());
            // The parts of the vector to the disc's right, top and middle.
            let [a, b, d] = [c.sin() * azimuth.sin(), c.sin() * azimuth.cos(), c.cos()];
            for (kind, side, want) in [
                (ProjectionKind::Lambert, -1.0, [a, b, d]),
                (ProjectionKind::Lambert, 1.0, [-a, b, -d]),
                (ProjectionKind::LambertPolar, -1.0, [a, d, -b]),
                (ProjectionKind::LambertPolar, 1.0, [-a, -d, -b]),
            ] {
                let got = kind.build().inverse(side * DISC + across, up);
                let got = got.unwrap_or_else(|| panic!("{} {c} {azimuth}", kind.name()));
                let off = distance(got, want);
                assert!(off < 1e-15, "{} {side} {c} {azimuth}: {off:e}", kind.name());
            }
        }
    }
}

/// Every place of each pseudocylinder is found, to rounding, right up to its
/// corners: none is lost to Newton's method.
#[test]
fn the_whole_globe_is_on_each_pseudocylinder() {
    for (kind, forward) in [
        (
            ProjectionKind::WinkelTripel,
            winkel as fn(f64, f64) -> (f64, f64),
        ),
        (ProjectionKind::EqualEarth, equal_earth),
    ] {
        let map = kind.build();
        for i in 0..=720 {
            for j in 0..=360 {
                let lon = f64::from(i) * 0.5 - 180.0;
                let lat = f64::from(j) * 0.5 - 90.0;
                let (x, y) = forward(lon.to_radians(), lat.to_radians());
                let got = map.inverse(x, y).unwrap_or_else(|| panic!("{lon} {lat}"));
                let off = distance(got, vector_from_lonlat(lon, lat));
                assert!(off < 3e-8, "{} {lon} {lat}: {off:e}", kind.name());
                if lat.abs() < 89.0 {
                    assert!(off < 1e-13, "{} {lon} {lat}: {off:e}", kind.name());
                }
            }
        }
    }
}

/// The border counts as on the map, and nothing past it does.
#[test]
fn the_outline_is_exact() {
    for (kind, forward) in [
        (
            ProjectionKind::WinkelTripel,
            winkel as fn(f64, f64) -> (f64, f64),
        ),
        (ProjectionKind::EqualEarth, equal_earth),
    ] {
        let map = kind.build();
        for lat in [-90.0_f64, -70.0, -5.0, 0.0, 41.0, 90.0] {
            for side in [-PI, PI] {
                let (x, y) = forward(side, lat.to_radians());
                assert!(map.inverse(x, y).is_some(), "{} {side} {lat}", kind.name());
                let out = x + 1e-9 * side.signum();
                assert!(
                    map.inverse(out, y).is_none(),
                    "{} {side} {lat}",
                    kind.name()
                );
            }
        }
        for lon in [-2.0, 0.0, 3.0] {
            for side in [-1.0, 1.0] {
                let (x, y) = forward(lon, side * FRAC_PI_2);
                assert!(map.inverse(x, y).is_some(), "{} {lon} {side}", kind.name());
                assert!(map.inverse(x, y + side * 1e-9).is_none(), "{}", kind.name());
            }
        }
    }
    for kind in [ProjectionKind::Lambert, ProjectionKind::LambertPolar] {
        let map = kind.build();
        for turn in 0..16 {
            let (sin, cos) = (f64::from(turn) / 16.0 * 2.0 * PI).sin_cos();
            for middle in [-DISC, DISC] {
                let at = |r: f64| map.inverse(middle + r * cos, r * sin);
                assert!(at(SQRT_2).is_some(), "{} {turn}", kind.name());
                assert!(at(SQRT_2 + 1e-9).is_none(), "{} {turn}", kind.name());
            }
        }
        assert!(map.inverse(0.0, 0.0).is_none());
        assert!(map.inverse(0.08, 0.0).is_none());
        // The one cut is the whole rim of the left disc.
        let cuts = kind.build().cuts();
        assert_eq!(cuts.len(), 1, "{}", kind.name());
        let rim = &cuts[0];
        let (first, last) = (rim[0], rim[rim.len() - 1]);
        assert!((first.0 - last.0).hypot(first.1 - last.1) < 1e-14);
        for &(x, y) in rim {
            assert!(((x + DISC).hypot(y) - SQRT_2).abs() < 1e-14, "{x} {y}");
        }
        for (axis, want) in [(0, -DISC - SQRT_2), (1, -SQRT_2)] {
            let lowest = rim.iter().map(|&(x, y)| [x, y][axis]).fold(0.0, f64::min);
            assert!((lowest - want).abs() < 1e-14, "{axis}: {lowest}");
        }
    }
    for kind in FLAT {
        let map = kind.build();
        for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1e300] {
            assert!(map.inverse(bad, 0.0).is_none(), "{} {bad}", kind.name());
            assert!(map.inverse(0.0, bad).is_none(), "{} {bad}", kind.name());
        }
    }
}

/// Equal Earth and Lambert's plates show every area at its own size: a little
/// square of the plane covers as much of the unit sphere.
#[test]
fn equal_area_maps_have_a_jacobian_of_one() {
    let h = 1e-5;
    for kind in [
        ProjectionKind::EqualEarth,
        ProjectionKind::Lambert,
        ProjectionKind::LambertPolar,
    ] {
        let map = kind.build();
        let e = map.extent();
        let mut seen = 0;
        for i in 0..80 {
            for j in 0..40 {
                let x = e.x_min + (f64::from(i) + 0.5) / 80.0 * (e.x_max - e.x_min);
                let y = e.y_min + (f64::from(j) + 0.5) / 40.0 * (e.y_max - e.y_min);
                let around = [(x + h, y), (x - h, y), (x, y + h), (x, y - h)];
                let around = around.map(|(x, y)| map.inverse(x, y));
                let [Some(e1), Some(e0), Some(n1), Some(n0)] = around else {
                    continue;
                };
                let a: [f64; 3] = std::array::from_fn(|k| (e1[k] - e0[k]) / (2.0 * h));
                let b: [f64; 3] = std::array::from_fn(|k| (n1[k] - n0[k]) / (2.0 * h));
                let cross = [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                ];
                let area = distance(cross, [0.0; 3]);
                assert!((area - 1.0).abs() < 1e-7, "{} {x} {y}: {area}", kind.name());
                seen += 1;
            }
        }
        assert!(seen > 2000, "{}: {seen}", kind.name());
    }
}

#[test]
fn the_projections_have_their_names_and_searches() {
    let names = [
        "tetra-rect",
        "equal-earth",
        "lambert",
        "lambert-polar",
        "winkel-tripel",
        "butterfly",
        "dymaxion",
    ];
    assert_eq!(ProjectionKind::ALL.map(ProjectionKind::name), names);
    assert_eq!(
        ProjectionKind::ALL.map(ProjectionKind::title),
        [
            "Tetrahedral rectangle",
            "Equal Earth",
            "Lambert equal-area hemispheres",
            "Lambert equal-area hemispheres, polar",
            "Winkel tripel",
            "Cahill butterfly",
            "Dymaxion",
        ]
    );
    for kind in ProjectionKind::ALL {
        assert_eq!(ProjectionKind::from_name(kind.name()), Some(kind));
    }
    assert_eq!(ProjectionKind::from_name("mollweide"), None);
    assert_eq!(
        ProjectionKind::ALL.map(ProjectionKind::method),
        [
            Method::Search,
            Method::Sweep(Sweep::CentralMeridian),
            Method::Sweep(Sweep::HemisphereMeridian),
            Method::Sweep(Sweep::PolarMeridian),
            Method::Sweep(Sweep::CentralMeridian),
            Method::Sweep(Sweep::Butterfly),
            Method::Net,
        ]
    );
}

fn mask(path: &str) -> LandMask {
    let image = image::open(repo_root().join(path)).unwrap().into_luma8();
    let land: Vec<bool> = image.pixels().map(|p| p.0[0] > 127).collect();
    LandMask::from_bools(image.width() as usize, image.height() as usize, &land).unwrap()
}

/// Every test world, with where the Python's sweeps of it are.
fn worlds() -> Vec<(String, String, serde_json::Value)> {
    let mut worlds = vec![(
        "fixtures/worlds/synthetic_land.png".to_owned(),
        "solver/synthetic".to_owned(),
        json("fixtures/solver/manifest.json")["synthetic"].clone(),
    )];
    for name in [
        "vesper",
        "earth-blue-marble",
        "earth-natural-earth",
        "synth-height",
        "synth-labelled",
        "synth-parchment",
        "synth-political",
    ] {
        worlds.push((
            format!("fixtures/testworlds/{name}_land.png"),
            format!("solver-worlds/{name}"),
            json(&format!("fixtures/solver-worlds/{name}/manifest.json")),
        ));
    }
    worlds
}

#[test]
#[allow(clippy::float_cmp, reason = "whole degrees and shares of a count")]
fn the_sweeps_give_the_pythons_answers() {
    for (land, fixtures, manifest) in worlds() {
        let mask = mask(&land);
        for (sweep, key) in [
            (Sweep::CentralMeridian, "central_meridian"),
            (Sweep::HemisphereMeridian, "hemisphere_meridian"),
            (Sweep::PolarMeridian, "central_meridian"),
        ] {
            let costs = read_f64(&format!("{fixtures}/{key}_cost.npy"));
            let got = sweep.costs(&mask);
            assert_eq!(got.len(), costs.data.len());
            for (i, (got, want)) in got.iter().zip(&costs.data).enumerate() {
                assert!((got - want).abs() < 1e-15, "{land} {key} {i}: {got} {want}");
            }
            let best = sweep.best(&mask).unwrap();
            let meridian = manifest[key]["lon0"].as_f64().unwrap();
            assert_eq!(best.meridian, meridian, "{land} {key}");
            assert_eq!(best.orientation, Orientation::about_poles(meridian));
            let cut = if sweep == Sweep::PolarMeridian {
                manifest["equator_land_fraction"].as_f64().unwrap()
            } else {
                manifest[key]["cut"].as_f64().unwrap()
            };
            assert!((best.cut - cut).abs() < 1e-15, "{land} {key}: {}", best.cut);
        }
    }
}

/// On a mask three pixels wide the equator's samples fall exactly half way
/// between pixels, where the Python's rounding gives the first column 481 of
/// its 1440 and the second 479.
#[test]
fn the_equator_is_sampled_as_the_python_samples_it() {
    for (column, count) in [(0, 481.0), (1, 479.0), (2, 480.0)] {
        let land: Vec<bool> = (0..3).map(|i| i == column).collect();
        let mask = LandMask::from_bools(3, 1, &land).unwrap();
        let cut = Sweep::PolarMeridian.best(&mask).unwrap().cut;
        assert!((cut - count / 1440.0).abs() < 1e-15, "{column}: {cut}");
    }
}

#[test]
fn a_sweep_refuses_a_world_with_nothing_to_choose() {
    for (land, want) in [
        (false, SolveError::NoLand(0.0)),
        (true, SolveError::NoSea(1.0)),
    ] {
        let mask = LandMask::from_bools(8, 4, &[land; 32]).unwrap();
        assert_eq!(Sweep::CentralMeridian.best(&mask), Err(want));
    }
}

/// The turn about the poles brings the asked longitude to where 0 was.
#[test]
fn a_central_meridian_is_a_turn_about_the_poles() {
    for degrees in [-180.0, -112.0, -1.0, 0.0, 41.0, 90.0, 179.0] {
        let turned = Orientation::about_poles(degrees).rotate(vector_from_lonlat(10.0, 25.0));
        let want = vector_from_lonlat(10.0 + degrees, 25.0);
        assert!(distance(turned, want) < 1e-15, "{degrees}");
    }
}

struct Picture {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

fn open(path: &str) -> Picture {
    let image = image::open(repo_root().join(path)).unwrap().into_rgb8();
    Picture {
        width: image.width() as usize,
        height: image.height() as usize,
        data: image.into_raw(),
    }
}

/// Whether the map's outline, or the picture's border, is within two pixels of
/// a pixel.
fn by_the_edge(map: &dyn Projection, (width, height): (usize, usize), at: usize) -> bool {
    let e = map.extent();
    let (col, row) = (at % width, at / width);
    if col < 2 || row < 2 || col + 2 >= width || row + 2 >= height {
        return true;
    }
    #[allow(clippy::cast_precision_loss, reason = "pixel numbers")]
    let on = |dx: f64, dy: f64| {
        let x = e.x_min + (col as f64 + dx) / width as f64 * (e.x_max - e.x_min);
        let y = e.y_max - (row as f64 + dy) / height as f64 * (e.y_max - e.y_min);
        map.inverse(x, y).is_some()
    };
    let spread = [-2.0, -1.0, 0.0, 0.5, 1.0, 2.0, 3.0];
    spread
        .iter()
        .any(|&dx| spread.iter().any(|&dy| !on(dx, dy)))
}

/// The pictures are the Python's, pixel for pixel, away from the outline. By it,
/// two things differ on purpose: the Python's Winkel tripel spills a little past
/// its oval, and where a map only touches the picture's border the Python
/// leaves out its outline and runs the graticule to the edge.
#[test]
fn pictures_are_the_pythons_away_from_the_outline() {
    let manifest = json("fixtures/solver/manifest.json");
    let chosen = &manifest["synthetic"];
    let source = open("fixtures/worlds/synthetic.png");
    let image = Image::new(source.width, source.height, &source.data).unwrap();
    for kind in FLAT {
        let key = match kind {
            ProjectionKind::Lambert => "hemisphere_meridian",
            _ => "central_meridian",
        };
        let turn = Orientation::about_poles(chosen[key]["lon0"].as_f64().unwrap());
        let map = kind.build();
        for (graticule, suffix) in [(Some(30.0), ""), (None, "_plain")] {
            let options = RenderOptions {
                width: 1000,
                graticule,
                ..RenderOptions::default()
            };
            let got = render(&image, map.as_ref(), turn, &options).unwrap();
            let name = format!("fixtures/renders/synthetic/{}{suffix}.png", kind.name());
            let want = open(&name);
            assert_eq!((got.width, got.height), (want.width, want.height));
            let pairs = got.data.chunks(3).zip(want.data.chunks(3));
            let mut by_edge = 0;
            for (i, (a, b)) in pairs.enumerate() {
                if a != b {
                    let size = (got.width, got.height);
                    assert!(by_the_edge(map.as_ref(), size, i), "{name}: pixel {i}");
                    by_edge += 1;
                }
            }
            // A thin ring: the outlines are some 3000 pixels long.
            assert!(by_edge < 2000, "{name}: {by_edge}");
        }
    }
}

/// The projection, with its box checked first: a survey of a box with no area,
/// or an endless one, does not come to an end.
fn boxed(kind: ProjectionKind) -> Box<dyn Cuts> {
    let map = kind.build();
    let e = map.extent();
    let sides = [e.x_max - e.x_min, e.y_max - e.y_min];
    assert!(sides.iter().all(|side| (1.0..10.0).contains(side)), "{e:?}");
    map
}

fn measured(kind: ProjectionKind) -> [f64; 6] {
    let detail = Detail {
        rows: 200,
        directions: 32,
        pairs: 1 << 18,
    };
    Survey::with(boxed(kind).as_ref(), detail).globe().values()
}

#[track_caller]
fn close(name: &str, got: [f64; 6], want: [f64; 6], allowed: [f64; 6]) {
    for i in 0..6 {
        assert!(
            (got[i] - want[i]).abs() <= allowed[i],
            "{name} measure {i}: {got:?} against {want:?}"
        );
    }
}

/// Against `tools/reference/measures_forward.py`, which works from the forward
/// formulae and random places, and against Goldberg and Gott's Table 1, which
/// is from 30,000 random points and so noisier, skewness most of all.
#[test]
fn the_measures_agree_with_the_forward_formulae_and_the_paper() {
    let winkel = measured(ProjectionKind::WinkelTripel);
    close(
        "winkel, forward",
        winkel,
        [0.4946, 0.2303, 0.7419, 0.3804, 0.3825, 0.25],
        [0.001, 0.001, 0.001, 0.004, 0.001, 1e-5],
    );
    close(
        "winkel, paper",
        winkel,
        [0.49, 0.22, 0.74, 0.34, 0.374, 0.25],
        [0.006, 0.011, 0.004, 0.04, 0.009, 1e-5],
    );
    // Equal Earth's pole lines are singular, its area being true: the strip the
    // survey passes over there holds a little of the isotropy and skewness.
    close(
        "equal earth, forward",
        measured(ProjectionKind::EqualEarth),
        [0.7282, 0.0, 0.7732, 0.6215, 0.3915, 0.25],
        [0.018, 2e-6, 0.005, 0.055, 0.001, 1e-5],
    );
    for kind in [ProjectionKind::Lambert, ProjectionKind::LambertPolar] {
        let got = measured(kind);
        close(
            "lambert, forward",
            got,
            [0.3650, 0.0, 0.5160, 0.1068, 0.4361, 0.5],
            [0.001, 1e-6, 0.001, 0.001, 0.001, 1e-4],
        );
        // The paper's "Lambert Azimuthal (2 hemisphere)". Its discs may stand
        // at another distance, which only distances feel.
        close(
            "lambert, paper",
            got,
            [0.36, 0.0, 0.52, 0.11, 0.432, 0.5],
            [0.007, 1e-6, 0.006, 0.006, 0.006, 1e-4],
        );
    }
}

/// The cuts over a world, against the sweep's own count of the same circle.
#[test]
fn the_cuts_on_land_are_the_sweeps() {
    let mask = mask("fixtures/testworlds/vesper_land.png");
    let share = mask.land_fraction();
    for (kind, sweep, circles) in [
        // Cuts on land over 4 pi times the land's share: the antimeridian is
        // half a great circle, the two rims one whole one.
        (ProjectionKind::WinkelTripel, Sweep::CentralMeridian, 0.25),
        (ProjectionKind::EqualEarth, Sweep::CentralMeridian, 0.25),
        (ProjectionKind::Lambert, Sweep::HemisphereMeridian, 0.5),
        (ProjectionKind::LambertPolar, Sweep::PolarMeridian, 0.5),
    ] {
        let best = sweep.best(&mask).unwrap();
        let survey = Survey::with(
            boxed(kind).as_ref(),
            Detail {
                rows: 60,
                directions: 4,
                pairs: 1 << 12,
            },
        );
        let got = survey.land(&mask, &[best.orientation])[0].unwrap().cuts;
        // The sweep counts latitudes evenly, which is the arc of a meridian.
        let want = best.cut * circles / share;
        assert!((got - want).abs() < 0.004, "{}: {got} {want}", kind.name());
    }
}

/// Heights on the plane beyond a pole line's are off, whatever their width.
#[test]
fn equal_earth_ends_at_the_poles_height() {
    let top = equal_earth(0.0, FRAC_PI_2).1;
    let map = ProjectionKind::EqualEarth.build();
    assert!((map.extent().y_max - top).abs() < 1e-15);
    assert!((FRAC_PI_3.sin() - 3f64.sqrt() / 2.0).abs() < 1e-15);
    assert!(map.inverse(0.0, top + 1e-9).is_none());
    assert!(map.inverse(0.0, -top - 1e-9).is_none());
}
