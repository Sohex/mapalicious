//! The flat nets, the butterfly and the Dymaxion: their inverses against the
//! Python's points and pictures, their cuts and seams against the polyhedra,
//! their measures against the forward formulae, and their searches.

// Coordinates, vectors and angles have their usual short names.
#![allow(clippy::many_single_char_names)]

mod support;

use std::f64::consts::{PI, SQRT_2};

use mapalicious::{
    Cuts, Detail, DymaxionNet, DymaxionOptions, Image, LandMask, MOST_FACES, NetError, Orientation,
    PolyhedralNet, Projection, ProjectionKind, RenderOptions, Survey, Sweep, render,
    solve_dymaxion, vector_from_lonlat,
};
use serde_json::Value;
use support::{read_f64, read_u8, repo_root};

const WORLDS: [&str; 7] = [
    "vesper",
    "earth-blue-marble",
    "earth-natural-earth",
    "synth-height",
    "synth-labelled",
    "synth-parchment",
    "synth-political",
];

fn json(path: &str) -> Value {
    let text = std::fs::read_to_string(repo_root().join(path)).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn triple(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    dot(
        a,
        [
            b[1] * c[2] - b[2] * c[1],
            b[2] * c[0] - b[0] * c[2],
            b[0] * c[1] - b[1] * c[0],
        ],
    )
}

fn quaternion(value: &Value) -> Orientation {
    let q: Vec<f64> = list(value).iter().map(number).collect();
    Orientation::new(q[0], q[1], q[2], q[3]).unwrap()
}

fn net_of(set: &Value) -> DymaxionNet {
    let tree: Vec<i64> = serde_json::from_value(set["tree_parent"].clone()).unwrap();
    DymaxionNet::new(&tree, number(&set["angle"])).unwrap()
}

/// The library's net for a configuration of the Python's, and how it is turned.
fn configured(name: &str, set: &Value) -> (PolyhedralNet, Orientation) {
    if name == "butterfly" {
        let join = number(&set["join_index"]);
        // At rest the wings touch at longitude 90, which is join 1 from 0.
        let turn = number(&set["lon0"]) + 90.0 * (join - 1.0);
        (PolyhedralNet::butterfly(), Orientation::about_poles(turn))
    } else {
        (net_of(set).map(), quaternion(&set["quaternion"]))
    }
}

const CONFIGURATIONS: [(&str, &str); 6] = [
    ("butterfly", "rest"),
    ("butterfly", "turned"),
    ("butterfly", "join0"),
    ("butterfly", "join3"),
    ("dymaxion", "rest"),
    ("dymaxion", "turned"),
];

/// The faces in the plane and on the globe are the Python's: so one butterfly,
/// turned about the poles, is all of them.
#[test]
fn the_faces_are_the_pythons() {
    let manifest = json("fixtures/points/manifest.json");
    for (name, configuration) in CONFIGURATIONS {
        let set = &manifest[name]["configurations"][configuration];
        let (map, turn) = configured(name, set);
        let faces = list(&set["faces2d"]);
        assert_eq!(map.faces().len(), faces.len());
        assert!(map.faces().len() <= MOST_FACES);
        for (i, face) in map.faces().iter().enumerate() {
            for corner in 0..3 {
                for (k, got) in face.plane[corner].into_iter().enumerate() {
                    let want = number(&faces[i][corner][k]);
                    let off = got - want;
                    assert!(off.abs() < 3e-15, "{name} {configuration} {i}: {off:e}");
                }
                let want = std::array::from_fn(|k| number(&set["faces3d"][i][corner][k]));
                let off = distance(turn.rotate(face.sphere[corner]), want);
                assert!(off < 2e-15, "{name} {configuration} {i}: {off:e}");
            }
            // The small form says where a corner is: weight one on itself.
            for (corner, want) in [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0]].into_iter().enumerate() {
                for (row, want) in face.rows.iter().zip(want) {
                    let got = row[0] * (face.plane[corner][0] - face.origin[0])
                        + row[1] * (face.plane[corner][1] - face.origin[1]);
                    assert!((got - want).abs() < 1e-14, "{got} {want}");
                }
            }
        }
        let extent = map.extent();
        let got = [extent.x_min, extent.x_max, extent.y_min, extent.y_max];
        for (got, want) in got.into_iter().zip(list(&set["extent"])) {
            assert!((got - number(want)).abs() < 3e-15, "{name} {configuration}");
        }
    }
}

#[test]
fn the_python_points_are_matched() {
    let manifest = json("fixtures/points/manifest.json");
    for (name, configuration) in CONFIGURATIONS {
        let set = &manifest[name]["configurations"][configuration];
        let (map, turn) = configured(name, set);
        let file = |what: &str| format!("points/{name}_{configuration}_{what}.npy");
        let points = read_f64(&file("points"));
        let vectors = read_f64(&file("vectors"));
        let valid = read_u8(&file("valid"));
        let mut compared = 0;
        for (i, xy) in points.data.chunks(2).enumerate() {
            let got = map.inverse(xy[0], xy[1]);
            let context = || format!("{name} {configuration} point {i} {xy:?}");
            assert_eq!(got.is_some(), valid.data[i] == 1, "{}", context());
            let Some(got) = got else { continue };
            let want = std::array::from_fn(|k| vectors.data[3 * i + k]);
            let off = distance(turn.rotate(got), want);
            assert!(off < 3e-15, "{}: off by {off:e}", context());
            compared += 1;
        }
        assert!(compared > 1000, "{name} {configuration}: {compared}");
    }
}

/// The two nets, and one the Python chose for a world.
fn nets() -> Vec<(&'static str, PolyhedralNet)> {
    let manifest = json("fixtures/points/manifest.json");
    let chosen = &manifest["dymaxion"]["configurations"]["rest"];
    vec![
        ("butterfly", PolyhedralNet::butterfly()),
        ("standard", DymaxionNet::standard().map()),
        ("chosen", net_of(chosen).map()),
    ]
}

/// East crossed with north points out of the globe everywhere, so nothing is
/// mirrored.
#[test]
fn no_map_is_mirrored() {
    for (name, map) in nets() {
        let e = map.extent();
        let h = 1e-6;
        let mut seen = 0;
        for i in 0..200 {
            for j in 0..100 {
                let x = e.x_min + (f64::from(i) + 0.5) / 200.0 * (e.x_max - e.x_min);
                let y = e.y_min + (f64::from(j) + 0.5) / 100.0 * (e.y_max - e.y_min);
                let at = [
                    map.inverse(x, y),
                    map.inverse(x + h, y),
                    map.inverse(x, y + h),
                ];
                let [Some(v), Some(east), Some(north)] = at else {
                    continue;
                };
                let step = |to: [f64; 3]| std::array::from_fn(|k| (to[k] - v[k]) / h);
                let turn = triple(v, step(east), step(north));
                assert!(turn > 0.1, "{name} {x} {y}: {turn}");
                seen += 1;
            }
        }
        assert!(seen > 6000, "{name}: {seen}");
    }
}

/// The standard net is what it says: a strip of ten from longitude -180
/// eastward, five caps up and five down.
#[test]
fn the_standard_net_is_a_level_strip_with_north_up() {
    let map = DymaxionNet::standard().map();
    let side = (map.faces()[0].plane[1][0] - map.faces()[0].plane[0][0])
        .hypot(map.faces()[0].plane[1][1] - map.faces()[0].plane[0][1]);
    // The icosahedron's side, for a sphere of radius 1.
    assert!((side - 4.0 / (10.0 + 2.0 * 5f64.sqrt()).sqrt()).abs() < 1e-15);
    let corners = || {
        map.faces()
            .iter()
            .flat_map(|f| f.plane.into_iter().zip(f.sphere))
    };
    let ring = 0.5f64.atan();
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for (at, vector) in corners() {
        if (vector[1] - ring.sin()).abs() < 1e-12 {
            high = high.max(at[1]);
            low = low.min(at[1]);
        }
    }
    // The northern ring lies on one level line, above the southern.
    assert!((high - low).abs() < 1e-14, "{low} {high}");
    for (at, vector) in corners() {
        if (vector[1] + ring.sin()).abs() < 1e-12 {
            assert!(
                (low - at[1] - side * 3f64.sqrt() / 2.0).abs() < 1e-14,
                "{at:?}"
            );
        }
        if vector[1] > 0.999 {
            assert!(at[1] > high + 0.8 * side, "{at:?}");
        }
    }
    // Longitudes grow to the right along the strip, from -180 at its left.
    let mut ring_corners: Vec<(f64, f64)> = corners()
        .filter(|(at, v)| (at[1] - low).abs() < 1e-9 && (v[1] - ring.sin()).abs() < 1e-12)
        .map(|(at, v)| (at[0], v[0].atan2(v[2]).to_degrees()))
        .collect();
    ring_corners.sort_by(|a, b| a.0.total_cmp(&b.0));
    ring_corners.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9);
    assert_eq!(ring_corners.len(), 6);
    for (k, &(x, lon)) in ring_corners.iter().enumerate() {
        let want = -180.0 + 72.0 * f64::from(u8::try_from(k % 5).unwrap());
        let off = (lon - want + 180.0).rem_euclid(360.0) - 180.0;
        assert!(off.abs() < 1e-9, "{k}: {lon}");
        let first = ring_corners[0].0;
        assert!((x - first - side * f64::from(u8::try_from(k).unwrap())).abs() < 1e-9);
    }
    assert_eq!(ProjectionKind::Dymaxion.build().extent(), map.extent());
}

/// The arcs of the globe that a map's cuts show, by their ends.
fn torn_arcs(map: &dyn Cuts) -> Vec<[[f64; 3]; 2]> {
    map.cuts()
        .iter()
        .map(|line| {
            assert_eq!(line.len(), 2);
            [line[0], line[1]].map(|(x, y)| map.inverse(x, y).expect("on the map"))
        })
        .collect()
}

/// Whether two arcs are one, either way round.
fn same_arc(a: [[f64; 3]; 2], b: [[f64; 3]; 2]) -> bool {
    let ends = |p: usize, q: usize| distance(a[0], b[p]) < 1e-8 && distance(a[1], b[q]) < 1e-8;
    ends(0, 1) || ends(1, 0)
}

/// The butterfly is torn along the meridians it touches at and opposite, and
/// along the half of the equator about the latter, where both wings are
/// notched: six quarter circles.
#[test]
fn the_butterflys_cuts_are_two_meridians_and_half_the_equator() {
    let at = |lon: f64| vector_from_lonlat(lon, 0.0);
    let (north, south) = ([0.0, 1.0, 0.0], [0.0, -1.0, 0.0]);
    let want = [
        [north, at(90.0)],
        [south, at(90.0)],
        [north, at(270.0)],
        [south, at(270.0)],
        [at(0.0), at(270.0)],
        [at(180.0), at(270.0)],
    ];
    let got = torn_arcs(&PolyhedralNet::butterfly());
    assert_eq!(got.len(), 6, "{got:?}");
    for want in want {
        assert_eq!(
            got.iter().filter(|&&g| same_arc(g, want)).count(),
            1,
            "{want:?}"
        );
    }
}

/// An icosahedron's net tears 11 of its 30 sides, those its tree does not hold,
/// each shown once.
#[test]
fn a_dymaxions_cuts_are_the_sides_its_tree_leaves_out() {
    for (name, map) in &nets()[1..] {
        let got = torn_arcs(map);
        assert_eq!(got.len(), 11, "{name}");
        for (i, &arc) in got.iter().enumerate() {
            let length = dot(arc[0], arc[1]).acos();
            assert!((length - 2f64.atan()).abs() < 1e-12, "{name}: {length}");
            assert!(
                !got[..i].iter().any(|&other| same_arc(arc, other)),
                "{name}"
            );
        }
        let seams = map.seams();
        let folds: Vec<_> = seams.iter().filter(|s| s.folded).collect();
        assert_eq!(folds.len(), 19, "{name}");
        // A fold's two faces show one side of the icosahedron, and no cut.
        for fold in folds {
            let ends = fold.ends.map(|(x, y)| map.inverse(x, y).unwrap());
            assert!(!got.iter().any(|&arc| same_arc(arc, ends)), "{name}");
        }
    }
}

/// Every seam is a side of a face, and the map runs on across those that are
/// folds and no others.
#[test]
fn the_map_runs_on_across_its_folds_alone() {
    for (name, map) in nets() {
        let seams = map.seams();
        let (mut folds, mut banks) = (0, 0);
        for seam in seams {
            let [a, b] = seam.ends;
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let length = dx.hypot(dy);
            assert!(length > 0.5, "{name}: {length}");
            let (nx, ny) = (-dy / length * 1e-7, dx / length * 1e-7);
            for share in [0.1, 0.5, 0.9] {
                let (x, y) = (a.0 + share * dx, a.1 + share * dy);
                assert!(map.inverse(x, y).is_some(), "{name} {x} {y}");
                let sides = [map.inverse(x + nx, y + ny), map.inverse(x - nx, y - ny)];
                if seam.folded {
                    let [Some(p), Some(q)] = sides else {
                        panic!("{name}: a fold at the edge, {x} {y}");
                    };
                    assert!(distance(p, q) < 1e-6, "{name} {x} {y}");
                } else {
                    assert_eq!(sides.iter().flatten().count(), 1, "{name} {x} {y}");
                }
            }
            if seam.folded {
                folds += 1;
            } else {
                banks += 1;
            }
        }
        // Each side the net tears has two banks.
        let want = if name == "butterfly" {
            (6, 12)
        } else {
            (19, 22)
        };
        assert_eq!((folds, banks), want, "{name}");
    }
}

#[test]
fn nothing_but_the_faces_is_on_a_net() {
    for (name, map) in nets() {
        for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1e300] {
            assert!(map.inverse(bad, 0.0).is_none(), "{name} {bad}");
            assert!(map.inverse(0.0, bad).is_none(), "{name} {bad}");
        }
        let e = map.extent();
        assert!(map.inverse(e.x_min, e.y_min).is_none(), "{name}");
        assert!(map.inverse(e.x_max, e.y_max).is_none(), "{name}");
    }
    // The wings touch in one point, with nothing above or below it.
    let map = PolyhedralNet::butterfly();
    assert!(map.inverse(0.0, 0.0).is_some());
    assert!(map.inverse(0.0, 0.01).is_none());
    assert!(map.inverse(0.0, -0.01).is_none());
    assert!(map.inverse(SQRT_2 / 2.0, SQRT_2 * 0.9).is_none());
}

#[test]
fn a_net_must_be_a_tree_of_neighbours() {
    let good = DymaxionNet::standard().tree_parent().to_vec();
    assert_eq!(
        DymaxionNet::new(&good, 2.5).unwrap().angle().to_bits(),
        2.5f64.to_bits()
    );
    assert_eq!(
        DymaxionNet::new(&good, 0.0).unwrap().tree_parent().to_vec(),
        good
    );
    let with = |at: usize, parent: i64| {
        let mut tree = good.clone();
        tree[at] = parent;
        DymaxionNet::new(&tree, 0.0)
    };
    assert_eq!(DymaxionNet::new(&good[1..], 0.0), Err(NetError::Length(19)));
    let long = [good.clone(), vec![0]].concat();
    assert_eq!(DymaxionNet::new(&long, 0.0), Err(NetError::Length(21)));
    for parent in [20, -2, i64::MAX] {
        assert_eq!(with(3, parent), Err(NetError::NotAFace { face: 3, parent }));
    }
    assert_eq!(with(1, -1), Err(NetError::Roots(2)));
    // Face 0 has sides with faces 1, 4 and 5 alone.
    assert_eq!(with(0, 5), Err(NetError::Roots(0)));
    assert_eq!(
        with(1, 18),
        Err(NetError::Apart {
            face: 1,
            parent: 18
        })
    );
    assert_eq!(with(1, 1), Err(NetError::Apart { face: 1, parent: 1 }));
    // Faces 5 and 10 hung from each other, and face 1 is the first whose way
    // to the root goes through them.
    assert_eq!(with(5, 10), Err(NetError::Loop(1)));
    for angle in [f64::NAN, f64::INFINITY] {
        let got = DymaxionNet::new(&good, angle).unwrap_err();
        assert!(matches!(got, NetError::Angle(_)), "{got:?}");
    }
    for (error, want) in [
        (NetError::Length(3), "20 entries, one a face, not 3"),
        (
            NetError::NotAFace {
                face: 2,
                parent: 25,
            },
            "face 2 has the parent 25",
        ),
        (NetError::Roots(2), "exactly one -1, the root, not 2"),
        (
            NetError::Apart { face: 1, parent: 9 },
            "face 1 cannot be unfolded from face 9",
        ),
        (NetError::Loop(7), "face 7's parents never reach the root"),
        (NetError::Angle(f64::INFINITY), "a finite number, not inf"),
    ] {
        assert!(error.to_string().contains(want), "{error}");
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

/// The pictures are the Python's, to the pixel.
#[test]
fn pictures_are_the_pythons() {
    let manifest = json("fixtures/solver/manifest.json");
    let chosen = &manifest["synthetic"];
    let source = open("fixtures/worlds/synthetic.png");
    let image = Image::new(source.width, source.height, &source.data).unwrap();
    let mut butterfly = chosen["butterfly"].clone();
    butterfly["join_index"] = butterfly["join"].clone();
    for (name, set) in [
        ("butterfly", &butterfly),
        ("dymaxion", &chosen["dymaxion"]["chosen"]),
    ] {
        let (map, turn) = configured(name, set);
        for (graticule, suffix) in [(Some(30.0), ""), (None, "_plain")] {
            let options = RenderOptions {
                width: 1000,
                graticule,
                ..RenderOptions::default()
            };
            let got = render(&image, &map, turn, &options).unwrap();
            let file = format!("fixtures/renders/synthetic/{name}{suffix}.png");
            let want = open(&file);
            assert_eq!((got.width, got.height), (want.width, want.height));
            let pairs = got.data.chunks(3).zip(want.data.chunks(3));
            let differ = pairs.filter(|(a, b)| a != b).count();
            assert_eq!(differ, 0, "{file}");
        }
    }
}

fn mask(path: &str) -> LandMask {
    let image = image::open(repo_root().join(path)).unwrap().into_luma8();
    let land: Vec<bool> = image.pixels().map(|p| p.0[0] > 127).collect();
    LandMask::from_bools(image.width() as usize, image.height() as usize, &land).unwrap()
}

/// Every test world, with where the Python's sweeps of it are.
fn worlds() -> Vec<(String, String, Value)> {
    let mut worlds = vec![(
        "fixtures/worlds/synthetic_land.png".to_owned(),
        "solver/synthetic".to_owned(),
        json("fixtures/solver/manifest.json")["synthetic"].clone(),
    )];
    for name in WORLDS {
        worlds.push((
            format!("fixtures/testworlds/{name}_land.png"),
            format!("solver-worlds/{name}"),
            json(&format!("fixtures/solver-worlds/{name}/manifest.json")),
        ));
    }
    worlds
}

/// The land on the half of the equator about a longitude, sampled as a
/// meridian is.
fn half_equator(mask: &LandMask, lon: f64) -> f64 {
    let land = (0..720)
        .filter(|&i| {
            let along = lon + (f64::from(i) * (179.8 / 719.0) - 89.9);
            mask.at((along + 180.0).rem_euclid(360.0) - 180.0, 0.0)
        })
        .count();
    f64::from(u32::try_from(land).unwrap()) / 720.0
}

/// The Python's costs are of the two meridians; the half of the equator that is
/// cut as well is added here, and the best of that is no worse on it than the
/// Python's choice.
#[test]
fn the_butterfly_sweep_is_the_pythons_and_the_equator() {
    for (land, fixtures, manifest) in worlds() {
        let mask = mask(&land);
        let meridians = read_f64(&format!("{fixtures}/butterfly_cost.npy"));
        assert_eq!(meridians.shape, [180, 4]);
        let got = Sweep::Butterfly.costs(&mask);
        assert_eq!(got.len(), 720);
        let want: Vec<f64> = meridians
            .data
            .iter()
            .enumerate()
            .map(|(i, &cost)| {
                let (step, join) = (i / 4, i % 4);
                let vertex = f64::from(u16::try_from(step).unwrap()) * 0.5;
                let opposite = f64::from(u8::try_from((join + 2) % 4).unwrap());
                cost + half_equator(&mask, vertex + 90.0 * opposite)
            })
            .collect();
        for (i, (got, want)) in got.iter().zip(&want).enumerate() {
            assert!((got - want).abs() < 1e-15, "{land} {i}: {got} {want}");
        }
        let best = (0..720).fold(0, |a, b| if want[b] < want[a] { b } else { a });
        let found = Sweep::Butterfly.best(&mask).unwrap();
        let vertex = f64::from(u16::try_from(best / 4).unwrap()) * 0.5;
        let join = u8::try_from(best % 4).unwrap();
        assert_eq!(found.meridian.to_bits(), vertex.to_bits(), "{land}");
        assert_eq!(found.join, Some(join), "{land}");
        assert!((found.cut - want[best] / 3.0).abs() < 1e-15, "{land}");
        let turn = Orientation::about_poles(vertex + 90.0 * (f64::from(join) - 1.0));
        assert_eq!(found.orientation, turn);

        let python = &manifest["butterfly"];
        let step = number(&python["lon0"]) * 2.0;
        let at = (0..180_u16)
            .find(|&i| (f64::from(i) - step).abs() < 0.5)
            .unwrap();
        let python =
            usize::from(at) * 4 + usize::try_from(python["join"].as_u64().unwrap()).unwrap();
        assert!(want[best] <= want[python], "{land}");
    }
}

/// The share of a net's cuts on land, as `measure` sees it, is what the search
/// that chose it said.
#[test]
fn the_cuts_on_land_are_the_searches() {
    let mask = mask("fixtures/testworlds/vesper_land.png");
    let share = mask.land_fraction();
    let detail = Detail {
        rows: 40,
        directions: 2,
        pairs: 1 << 10,
    };
    let cuts = |map: &dyn Cuts, turn| {
        Survey::with(map, detail).land(&mask, &[turn])[0]
            .unwrap()
            .cuts
    };

    // Three half circles.
    let found = Sweep::Butterfly.best(&mask).unwrap();
    let got = cuts(&PolyhedralNet::butterfly(), found.orientation);
    let want = found.cut * 0.75 / share;
    assert!((got - want).abs() < 0.004, "{got} {want}");

    let options = DymaxionOptions {
        trials: 100,
        keep: 4,
        steps: 50,
        ..DymaxionOptions::default()
    };
    let found = solve_dymaxion(&mask, &options).unwrap();
    let got = cuts(&found.net.map(), found.orientation);
    // Eleven sides of an icosahedron.
    let want = found.torn * 11.0 * 2f64.atan() / (4.0 * PI * share);
    assert!((got - want).abs() < 0.004, "{got} {want}");
    let e = found.net.map().extent();
    // The box has a fiftieth of its width to spare all round.
    let (width, height) = (e.x_max - e.x_min, e.y_max - e.y_min);
    let pad = 0.02 * width / 1.04;
    let (width, height) = (width - 2.0 * pad, height - 2.0 * pad);
    assert!((found.aspect - width / height).abs() < 1e-9);
    let face = 3f64.sqrt() / 4.0 * 16.0 / (10.0 + 2.0 * 5f64.sqrt());
    assert!((found.fill - 20.0 * face / (width * height)).abs() < 1e-9);
}

/// The median over ten seeds of what the Python scores a net: land torn and
/// room wasted.
fn median_score(world: &str, options: &DymaxionOptions) -> f64 {
    let mask = mask(&format!("fixtures/testworlds/{world}_land.png"));
    let mut scores: Vec<f64> = (0..10)
        .map(|seed| {
            let options = DymaxionOptions {
                seed,
                ..options.clone()
            };
            let found = solve_dymaxion(&mask, &options).unwrap();
            println!(
                "{world} seed {seed}: torn {:.4} fill {:.4} aspect {:.2}",
                found.torn, found.fill, found.aspect
            );
            2.5 * found.torn + 1.0 - found.fill
        })
        .collect();
    scores.sort_by(f64::total_cmp);
    f64::midpoint(scores[4], scores[5])
}

/// ```sh
/// cargo test --release -p mapalicious --features rayon --test nets -- --ignored --nocapture
/// ```
#[test]
#[ignore = "half a minute in release"]
fn the_dymaxion_does_at_least_as_well_as_the_pythons_over_ten_seeds() {
    for world in WORLDS {
        let stats = json(&format!("fixtures/seed-stats/{world}.json"));
        let want = number(&stats["median"]["dymaxion"]["choice_score"]);
        let got = median_score(world, &DymaxionOptions::default());
        println!("{world}: median {got:.4}, the Python's {want:.4}");
        assert!(got <= want, "{world}: {got} {want}");
    }
}

/// The same answer on any number of threads, for a seed, and another for
/// another.
#[test]
fn the_dymaxion_search_is_the_same_every_time() {
    let mask = mask("fixtures/testworlds/vesper_land.png");
    let with = |seed| {
        let options = DymaxionOptions {
            seed,
            trials: 50,
            keep: 3,
            steps: 20,
            candidates: 20,
            ..DymaxionOptions::default()
        };
        solve_dymaxion(&mask, &options).unwrap()
    };
    assert_eq!(with(1), with(1));
    assert_ne!(with(1).orientation, with(2).orientation);
    let manifest = json("fixtures/solver/manifest.json");
    let trials = manifest["synthetic"]["dymaxion"]["trials"]
        .as_u64()
        .unwrap();
    assert_eq!(u64::from(DymaxionOptions::default().trials), trials);
}

fn measured(map: &dyn Cuts) -> [f64; 6] {
    let e = map.extent();
    let sides = [e.x_max - e.x_min, e.y_max - e.y_min];
    assert!(sides.iter().all(|side| (1.0..10.0).contains(side)), "{e:?}");
    let detail = Detail {
        rows: 200,
        directions: 32,
        pairs: 1 << 18,
    };
    Survey::with(map, detail).globe().values()
}

/// Against `tools/reference/measures_forward.py`, which walks random great
/// circles over the faces by the forward gnomonic formulae, and so meets the
/// bend and the change of speed at each fold. Its flexion and skewness are
/// within a few thousandths from one seed to another.
#[test]
fn the_measures_agree_with_the_forward_formulae() {
    for (name, map, want) in [
        (
            "butterfly",
            PolyhedralNet::butterfly(),
            [0.1826, 0.3172, 0.1645, 0.7925, 0.4325, 0.75],
        ),
        (
            "dymaxion",
            DymaxionNet::standard().map(),
            [0.0738, 0.1321, 0.1475, 0.4948, 0.4554, 0.9691],
        ),
    ] {
        let got = measured(&map);
        let allowed = [0.0015, 0.0015, 0.005, 0.006, 0.003, 1e-4];
        for i in 0..6 {
            assert!(
                (got[i] - want[i]).abs() <= allowed[i],
                "{name} measure {i}: {got:?} against {want:?}"
            );
        }
    }
}
