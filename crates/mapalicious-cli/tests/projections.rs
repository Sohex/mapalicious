//! `--projection`, `--all` and `--transparent`, as a user gives them.

use std::fs;

use mapalicious::{LandMask, Orientation, ProjectionKind, Sweep};
use serde_json::Value;

mod dir;
use dir::{Dir, fixture};

const WORLD: &str = "worlds/synthetic.png";
const LAND: &str = "worlds/synthetic_land.png";
const NAMES: [&str; 7] = [
    "tetra-rect",
    "equal-earth",
    "lambert",
    "lambert-polar",
    "winkel-tripel",
    "butterfly",
    "dymaxion",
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
    assert_eq!(said.matches("wrote o-").count(), 7, "{said}");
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
        // And the same quaternion on the projection named, which for the
        // Dymaxion leaves out the net.
        if name == "dymaxion" {
            continue;
        }
        let q = quaternion(&json(&dir, &file))
            .quaternion()
            .map(|c| c.to_string());
        let q = format!("--quaternion={}", q.join(","));
        // A file that names the wide frame needs the same said by hand.
        let slide = json(&dir, &file)["slide"]
            .as_f64()
            .map(|s| format!("--slide={s}"));
        let frame: Vec<&str> = match &slide {
            Some(slide) => vec!["--frame=wide", slide],
            None => Vec::new(),
        };
        let args = [
            "render",
            &world,
            "--projection",
            name,
            &q,
            "--width",
            "120",
            "-o",
            "named.png",
        ];
        dir.succeed(&[&args[..], &frame].concat());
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
        ("butterfly", 356),
        ("dymaxion", 296),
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

fn text(dir: &Dir, name: &str) -> String {
    fs::read_to_string(dir.path(name)).unwrap()
}

/// The butterfly's answer is a vertex longitude and a join, which the file
/// holds as one turn about the poles.
#[test]
fn the_butterfly_is_solved_to_a_turn_about_the_poles() {
    let dir = Dir::new("butterfly");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let solve = [
        "solve",
        &world,
        "--mask",
        &land,
        "--projection",
        "butterfly",
    ];
    let said = dir.succeed(&[&solve[..], &["-o", "o.json"]].concat());
    let file = json(&dir, "o.json");
    assert_eq!(file["projection"], "butterfly");
    assert_eq!(file.get("mesh"), None);
    assert_eq!(file.get("net"), None);
    let pixels = image::open(&land).unwrap().into_luma8();
    let land_pixels: Vec<bool> = pixels.as_raw().iter().map(|&v| v >= 128).collect();
    let mask = LandMask::from_bools(
        pixels.width() as usize,
        pixels.height() as usize,
        &land_pixels,
    )
    .unwrap();
    let found = Sweep::Butterfly.best(&mask).unwrap();
    let want = format!(
        "butterfly: vertex at longitude {}, join {}, {:.1}% of the cut on land",
        found.meridian,
        found.join.unwrap(),
        found.cut * 100.0
    );
    assert!(said.contains(&want), "{said} lacks {want}");
    for (got, want) in quaternion(&file)
        .quaternion()
        .into_iter()
        .zip(found.orientation.quaternion())
    {
        assert!((got - want).abs() < 4e-16);
    }
    assert!((file["score"]["cut"].as_f64().unwrap() - found.cut).abs() < 1e-15);
}

/// The Dymaxion's file carries its net, which render and measure go by. Without
/// it, or with a bare quaternion, they draw the standard one and say so.
#[test]
fn the_dymaxion_is_solved_to_a_turn_and_a_net() {
    let dir = Dir::new("dymaxion");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let solve = [
        "solve",
        &world,
        "--mask",
        &land,
        "--projection",
        "dymaxion",
        "--seed",
        "4",
        "--trials",
        "100",
    ];
    let said = dir.succeed(&[&solve[..], &["-o", "o.json"]].concat());
    let file = json(&dir, "o.json");
    assert_eq!(file["projection"], "dymaxion");
    assert_eq!(file.get("mesh"), None);
    assert_eq!(file["net"]["tree_parent"].as_array().unwrap().len(), 20);
    let cut = file["score"]["cut"].as_f64().unwrap();
    let filled = file["score"]["fill"].as_f64().unwrap();
    assert!(
        (0.0..0.3).contains(&cut) && (0.4..0.9).contains(&filled),
        "{cut} {filled}"
    );
    let want = format!(
        "dymaxion: {:.1}% of the cut on land, the net filling {:.1}% of a page",
        cut * 100.0,
        filled * 100.0
    );
    assert!(said.contains(&want), "{said} lacks {want}");
    // The seed decides.
    dir.succeed(&[&solve[..], &["-o", "again.json"]].concat());
    assert_eq!(text(&dir, "o.json"), text(&dir, "again.json"));

    let note = "no net is given, so the standard one is drawn";
    let render = |more: &[&str], out: &str| {
        let args = ["render", &world, "--width", "150", "-o", out];
        dir.succeed(&[&args[..], more].concat())
    };
    let said = render(&["--orientation", "o.json"], "solved.png");
    assert!(!said.contains(note), "{said}");

    let mut bare = file.clone();
    bare.as_object_mut().unwrap().remove("net");
    dir.write("bare.json", bare.to_string());
    let said = render(&["--orientation", "bare.json"], "bare.png");
    assert!(said.contains(note), "{said}");
    let q = quaternion(&file).quaternion().map(|c| c.to_string());
    let q = format!("--quaternion={}", q.join(","));
    let said = render(&["--projection", "dymaxion", &q], "quaternion.png");
    assert!(said.contains(note), "{said}");
    assert_eq!(dir.picture("bare.png"), dir.picture("quaternion.png"));
    assert_ne!(dir.picture("bare.png"), dir.picture("solved.png"));
    let said = render(&["--projection", "butterfly"], "other.png");
    assert!(!said.contains(note), "{said}");

    let measure = |args: &[&str]| -> (Value, String) {
        let out = assert_cmd::Command::new(env!("CARGO_BIN_EXE_mapalicious"))
            .current_dir(&dir.0)
            .args(["measure", "--json"])
            .args(args)
            .assert()
            .success();
        let out = out.get_output();
        (
            serde_json::from_slice(&out.stdout).unwrap(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (standard, said) = measure(&["--projection", "dymaxion"]);
    assert!(said.contains(note), "{said}");
    let (solved, said) = measure(&[&world, "--mask", &land, "--orientation", "o.json"]);
    assert!(!said.contains(note), "{said}");
    // Another net has other distances, but the same eleven torn sides.
    let of = |v: &Value, name: &str| v["globe"][name].as_f64().unwrap();
    assert!((of(&standard, "cuts") - 0.9691).abs() < 1e-4);
    assert!((of(&solved, "cuts") - of(&standard, "cuts")).abs() < 1e-12);
    assert!((of(&solved, "distance") - of(&standard, "distance")).abs() > 1e-4);
    // And its cuts on land are those the search counted.
    let share = {
        let pixels = image::open(&land).unwrap().into_luma8();
        let land: Vec<bool> = pixels.as_raw().iter().map(|&v| v >= 128).collect();
        LandMask::from_bools(pixels.width() as usize, pixels.height() as usize, &land)
            .unwrap()
            .land_fraction()
    };
    let want = cut * of(&standard, "cuts") / share;
    let got = solved["land"]["cuts"].as_f64().unwrap();
    assert!((got - want).abs() < 0.005, "{got} {want}");
}

#[test]
fn a_dymaxion_file_with_a_bad_net_stops_the_command() {
    let dir = Dir::new("bad-net");
    let world = fixture(WORLD);
    dir.write(
        "bad.json",
        r#"{"version": 1, "projection": "dymaxion", "quaternion": [1, 0, 0, 0],
            "net": {"tree_parent": [-1], "angle": 0}}"#,
    );
    dir.refuse(
        &["render", &world, "--orientation", "bad.json", "-o", "m.png"],
        1,
        &["bad.json", "\"net\": tree_parent must have 20 entries"],
    );
    dir.refuse(
        &["measure", "--orientation", "bad.json", &world],
        1,
        &["bad.json", "20 entries"],
    );
    let land = fixture(LAND);
    dir.refuse(
        &[
            "solve",
            &world,
            "--mask",
            &land,
            "--projection",
            "butterfly",
            "--seed",
            "1",
            "-o",
            "o.json",
        ],
        2,
        &["searches of tetra-rect and dymaxion; butterfly tries every half degree and join"],
    );
    assert_eq!(dir.files(), ["bad.json"]);
}
