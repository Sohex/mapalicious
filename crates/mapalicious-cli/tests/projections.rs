//! `--projection`, `--all` and `--transparent`, as a user gives them.

use std::fs;

use mapalicious::{LandMask, Orientation, ProjectionKind, Sweep};
use serde_json::Value;

mod dir;
use dir::{Dir, fixture};

const WORLD: &str = "worlds/synthetic.png";
const LAND: &str = "worlds/synthetic_land.png";
const NAMES: [&str; 5] = [
    "tetra-rect",
    "equal-earth",
    "lambert",
    "lambert-polar",
    "winkel-tripel",
];

fn json(dir: &Dir, name: &str) -> Value {
    serde_json::from_slice(&fs::read(dir.path(name)).unwrap()).unwrap()
}

fn quaternion(value: &Value) -> Orientation {
    let q: Vec<f64> = value["quaternion"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    Orientation::new(q[0], q[1], q[2], q[3]).unwrap()
}

/// The sweeps' answers for the synthetic world are the Python's.
#[test]
fn a_sweep_writes_the_pythons_meridian_and_its_cut() {
    let dir = Dir::new("sweeps");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let manifest: Value =
        serde_json::from_slice(&fs::read(fixture("solver/manifest.json")).unwrap()).unwrap();
    let python = &manifest["synthetic"];
    for (name, key) in [
        ("equal-earth", "central_meridian"),
        ("winkel-tripel", "central_meridian"),
        ("lambert", "hemisphere_meridian"),
        ("lambert-polar", "central_meridian"),
    ] {
        let said = dir.succeed(&[
            "solve",
            &world,
            "--mask",
            &land,
            "--projection",
            name,
            "-o",
            "o.json",
        ]);
        let meridian = python[key]["lon0"].as_f64().unwrap();
        assert!(
            said.contains(&format!("longitude {meridian} in the middle")),
            "{said}"
        );
        let file = json(&dir, "o.json");
        assert_eq!(file["projection"], name);
        assert_eq!(file.get("mesh"), None);
        let want = Orientation::about_poles(meridian).quaternion();
        for (got, want) in quaternion(&file).quaternion().into_iter().zip(want) {
            // Reading normalises again, which may move the last bit.
            assert!((got - want).abs() < 4e-16, "{name}: {got} {want}");
        }
        let cut = if name == "lambert-polar" {
            python["equator_land_fraction"].as_f64().unwrap()
        } else {
            python[key]["cut"].as_f64().unwrap()
        };
        assert_eq!(file["score"].as_object().unwrap().len(), 1);
        assert!((file["score"]["cut"].as_f64().unwrap() - cut).abs() < 1e-15);
        assert!(
            said.contains(&format!("{:.1}% of the cut", cut * 100.0)),
            "{said}"
        );
    }
}

/// `solve --all` then `render --all` of what it wrote draws the same pictures
/// as each projection alone.
#[test]
fn all_is_each_projection_alone() {
    let dir = Dir::new("all");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let said = dir.succeed(&[
        "solve",
        &world,
        "--mask",
        &land,
        "--trials",
        "300",
        "--seed",
        "3",
        "--all",
        "-o",
        "o.json",
        "--preview",
        "check.png",
    ]);
    assert_eq!(said.matches("wrote o-").count(), 5, "{said}");
    let mut files: Vec<String> = NAMES.iter().map(|n| format!("o-{n}.json")).collect();
    files.push("check.png".to_owned());
    files.sort();
    assert_eq!(dir.files(), files);
    for name in NAMES {
        assert_eq!(json(&dir, &format!("o-{name}.json"))["projection"], name);
    }

    dir.succeed(&[
        "render",
        &world,
        "--all",
        "--orientation",
        "o.json",
        "--width",
        "120",
        "-o",
        "map.png",
    ]);
    for name in NAMES {
        // The file says which projection it is for.
        let file = format!("o-{name}.json");
        dir.succeed(&[
            "render",
            &world,
            "--orientation",
            &file,
            "--width",
            "120",
            "-o",
            "one.png",
        ]);
        let one = dir.picture("one.png");
        assert!(dir.picture(&format!("map-{name}.png")) == one, "{name}");
        // And the same quaternion on the projection named.
        let q = quaternion(&json(&dir, &file))
            .quaternion()
            .map(|c| c.to_string());
        let q = format!("--quaternion={}", q.join(","));
        dir.succeed(&[
            "render",
            &world,
            "--projection",
            name,
            &q,
            "--width",
            "120",
            "-o",
            "named.png",
        ]);
        assert!(dir.picture("named.png") == one, "{name}");
    }
}

/// At 400 wide the world's rows are averaged along themselves, in place for the
/// last map drawn, so none before it may have done so.
#[test]
fn a_map_drawn_among_others_reads_the_picture_as_it_is() {
    let dir = Dir::new("all-wide");
    let world = fixture(WORLD);
    dir.succeed(&["render", &world, "--all", "--width", "400", "-o", "map.png"]);
    for name in NAMES {
        dir.succeed(&[
            "render",
            &world,
            "--projection",
            name,
            "--width",
            "400",
            "-o",
            "one.png",
        ]);
        let one = dir.picture("one.png");
        assert!(dir.picture(&format!("map-{name}.png")) == one, "{name}");
    }
}

#[test]
fn the_maps_have_their_shapes() {
    let dir = Dir::new("shapes");
    let world = fixture(WORLD);
    let said = dir.succeed(&["render", &world, "--all", "--width", "600", "-o", "m.jpg"]);
    assert_eq!(said.matches("rest position").count(), 1, "{said}");
    // The sizes of the Python's pictures at 1000 wide, scaled.
    for (name, height) in [
        ("tetra-rect", 346),
        ("equal-earth", 292),
        ("lambert", 283),
        ("lambert-polar", 283),
        ("winkel-tripel", 367),
    ] {
        let picture = dir.picture(&format!("m-{name}.jpg"));
        assert_eq!(picture.dimensions(), (600, height), "{name}");
    }
}

#[test]
fn a_png_can_be_left_transparent_outside_the_map() {
    let dir = Dir::new("clear");
    let world = fixture(WORLD);
    let args = [
        "render",
        &world,
        "--projection",
        "lambert",
        "--transparent",
        "--width",
        "200",
        "-o",
        "map.png",
    ];
    dir.succeed(&args);
    let picture = image::open(dir.path("map.png")).unwrap();
    assert_eq!(picture.color(), image::ColorType::Rgba8);
    let picture = picture.into_rgba8();
    assert_eq!(picture.get_pixel(0, 0).0, [0, 0, 0, 0]);
    assert_eq!(picture.get_pixel(100, 47).0[3], 0, "between the discs");
    assert_eq!(picture.get_pixel(50, 47).0[3], 255);
    // Without it the picture has no alpha.
    dir.succeed(&[
        "render",
        &world,
        "--projection",
        "lambert",
        "--width",
        "200",
        "-o",
        "map.png",
    ]);
    let picture = image::open(dir.path("map.png")).unwrap();
    assert_eq!(picture.color(), image::ColorType::Rgb8);
}

#[test]
fn what_cannot_be_done_is_refused_before_anything_is_written() {
    let dir = Dir::new("refusals");
    let world = fixture(WORLD);
    dir.write(
        "winkel.json",
        r#"{"version": 1, "projection": "winkel-tripel", "quaternion": [1, 0, 0, 0]}"#,
    );
    for (more, status, want) in [
        (
            &["--transparent", "-o", "m.jpg"][..],
            2,
            "a JPEG cannot be transparent",
        ),
        (
            &["--transparent", "--all", "-o", "m.jpeg"],
            2,
            "a JPEG cannot be transparent",
        ),
        (
            &[
                "--orientation",
                "winkel.json",
                "--projection",
                "lambert",
                "-o",
                "m.png",
            ],
            2,
            "the file is for winkel-tripel, not lambert",
        ),
        // With --all each projection reads its own file.
        (
            &["--orientation", "winkel.json", "--all", "-o", "m.png"],
            1,
            "winkel-tetra-rect.json",
        ),
    ] {
        let mut args = vec!["render", world.as_str()];
        args.extend(more);
        dir.refuse(&args, status, &[want]);
    }
    let land = fixture(LAND);
    for option in [["--seed", "1"], ["--trials", "10"]] {
        let mut args = vec!["solve", &world, "--mask", &land, "--projection", "lambert"];
        args.extend(option);
        args.extend(["-o", "o.json"]);
        dir.refuse(&args, 2, &["--seed and --trials are for", "lambert tries"]);
    }
    dir.refuse(
        &[
            "measure",
            "--orientation",
            "winkel.json",
            "--projection",
            "lambert",
            &world,
        ],
        2,
        &["the file is for winkel-tripel, not lambert"],
    );
    assert_eq!(dir.files(), ["winkel.json"]);
}

/// A file of each output of `--all` is checked before any is written.
#[test]
fn one_output_that_cannot_be_written_stops_them_all() {
    let dir = Dir::new("blocked");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    fs::create_dir(dir.path("m-winkel-tripel.png")).unwrap();
    dir.refuse(
        &["render", &world, "--all", "-o", "m.png"],
        1,
        &["m-winkel-tripel.png", "not a file"],
    );
    fs::create_dir(dir.path("o-winkel-tripel.json")).unwrap();
    dir.refuse(
        &["solve", &world, "--mask", &land, "--all", "-o", "o.json"],
        1,
        &["o-winkel-tripel.json", "not a file"],
    );
    assert_eq!(dir.files(), ["m-winkel-tripel.png", "o-winkel-tripel.json"]);
}

#[test]
fn measure_takes_the_projection_asked_for_or_the_files() {
    let dir = Dir::new("measure-projection");
    dir.write(
        "winkel.json",
        r#"{"version": 1, "projection": "winkel-tripel", "quaternion": [1, 0, 0, 0]}"#,
    );
    let world = fixture(WORLD);
    let land = fixture(LAND);
    let measure = |args: &[&str]| -> Value {
        let out = assert_cmd::Command::new(env!("CARGO_BIN_EXE_mapalicious"))
            .current_dir(&dir.0)
            .args(["measure", "--json"])
            .args(args)
            .assert()
            .success();
        serde_json::from_slice(&out.get_output().stdout).unwrap()
    };
    let asked = measure(&["--projection", "winkel-tripel"]);
    assert_eq!(asked["projection"], "winkel-tripel");
    // The paper's Winkel tripel.
    assert!((asked["globe"]["isotropy"].as_f64().unwrap() - 0.49).abs() < 0.006);
    assert!((asked["globe"]["cuts"].as_f64().unwrap() - 0.25).abs() < 1e-5);
    let read = measure(&[&world, "--mask", &land, "--orientation", "winkel.json"]);
    assert_eq!(read["projection"], "winkel-tripel");
    assert_eq!(read["globe"], asked["globe"]);
    // The land's cuts are the sweep's count of the antimeridian, over twice the
    // share of the globe that is land.
    let image = image::open(fixture(LAND)).unwrap().into_luma8();
    let pixels: Vec<bool> = image.as_raw().iter().map(|&v| v >= 128).collect();
    let mask =
        LandMask::from_bools(image.width() as usize, image.height() as usize, &pixels).unwrap();
    // At rest the antimeridian is the one of central meridian 0.
    let along = Sweep::CentralMeridian.costs(&mask)[180];
    let want = along * 0.25 / mask.land_fraction();
    let got = read["land"]["cuts"].as_f64().unwrap();
    assert!((got - want).abs() < 0.004, "{got} {want}");
    assert_eq!(ProjectionKind::ALL.map(ProjectionKind::name), NAMES);
}
