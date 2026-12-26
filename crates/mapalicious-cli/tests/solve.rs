//! `mapalicious solve`, as a user runs it. The searches are kept short with
//! `--trials`.

use std::fs;

use mapalicious::{LandMask, Orientation, Samples, Solver, TetraRect};
use serde_json::Value;

mod dir;
use dir::{Dir, fixture};

/// The orientation and scores of a file.
fn answer(dir: &Dir, name: &str) -> (Orientation, [f64; 3]) {
    let value: Value = serde_json::from_slice(&fs::read(dir.path(name)).unwrap()).unwrap();
    assert_eq!(value["version"], 1);
    assert_eq!(value["projection"], "tetra-rect");
    assert_eq!(value["mesh"], "n16-w0.5-smooth");
    let q: Vec<f64> = value["quaternion"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let score = ["cut", "shape_excess", "misscaled"].map(|k| value["score"][k].as_f64().unwrap());
    (Orientation::new(q[0], q[1], q[2], q[3]).unwrap(), score)
}

/// The exact score of an orientation on the world of a fixture mask.
fn scored(mask: &str, q: Orientation) -> [f64; 3] {
    let image = image::open(fixture(mask)).unwrap().into_luma8();
    let land: Vec<bool> = image.as_raw().iter().map(|&v| v >= 128).collect();
    let mask =
        LandMask::from_bools(image.width() as usize, image.height() as usize, &land).unwrap();
    let samples = Samples::dense(&TetraRect::new());
    let score = Solver::new(&mask, &samples).unwrap().score(q);
    [score.cut, score.shape_excess, score.misscaled]
}

const WORLD: &str = "worlds/synthetic.png";
const LAND: &str = "worlds/synthetic_land.png";

#[test]
fn a_solved_orientation_is_written_and_drawn() {
    let dir = Dir::new("solve-draw");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let said = dir.succeed(&[
        "solve", &world, "--mask", &land, "--trials", "2000", "-o", "o.json",
    ]);
    for part in [
        "land from the mask",
        "of the globe's area is land",
        "of the map's cut is land",
        "shapes on land are stretched by",
        "of the land is badly mis-sized",
        "limits",
        "wrote o.json",
        "solved",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let (q, score) = answer(&dir, "o.json");
    // What is written and what is said are the exact scores of the orientation.
    for (got, want) in score.iter().zip(scored(LAND, q)) {
        assert!((got - want).abs() < 1e-12, "{got} {want}");
    }
    let cut = format!("{:.1}% of the map's cut", score[0] * 100.0);
    assert!(said.contains(&cut), "{cut}: {said}");
    // A world half sea has orientations within the usual limits, or near.
    assert!(score[0] <= 0.143, "{score:?}");
    dir.succeed(&[
        "render",
        &world,
        "--orientation",
        "o.json",
        "--width",
        "100",
        "-o",
        "map.png",
    ]);
}

#[test]
fn the_seed_decides_the_answer_and_threads_do_not() {
    let dir = Dir::new("solve-seed");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let solve = |name: &str, seed: &str, threads: &str| {
        let args = [
            "solve", &world, "--mask", &land, "--trials", "300", "--seed", seed, "-o", name,
        ];
        assert_cmd::Command::new(env!("CARGO_BIN_EXE_mapalicious"))
            .current_dir(&dir.0)
            .env("RAYON_NUM_THREADS", threads)
            .args(args)
            .assert()
            .success();
        fs::read(dir.path(name)).unwrap()
    };
    let one = solve("one.json", "5", "1");
    assert_eq!(solve("four.json", "5", "4"), one);
    assert_ne!(solve("other.json", "6", "4"), one);
}

#[test]
fn land_is_found_by_the_look_of_a_picture_and_shown() {
    let dir = Dir::new("solve-detect");
    let world = fixture("testworlds/vesper.jpg");
    let said = dir.succeed(&[
        "solve",
        &world,
        "--trials",
        "100",
        "--preview",
        "check.png",
        "-o",
        "o.json",
    ]);
    for part in [
        "land from the look of",
        "confidence fair",
        "wrote check.png",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert_eq!(dir.files(), ["check.png", "o.json"]);
}

#[test]
fn a_doubtful_mask_stops_the_command_unless_accepted() {
    let dir = Dir::new("solve-doubt");
    let world = fixture("testworlds/synth-labelled.png");
    let args = [
        "solve",
        &world,
        "--trials",
        "100",
        "--preview",
        "check.png",
        "-o",
        "o.json",
    ];
    let (status, said) = dir.run(&args);
    assert_eq!(status, 1, "{said}");
    for part in [
        "confidence low",
        "wrote check.png",
        "so nothing is solved",
        "look at check.png",
        "--accept-low-confidence",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert!(!said.contains("cut is land"), "{said}");
    assert_eq!(dir.files(), ["check.png"]);
    dir.succeed(&[&args[..], &["--accept-low-confidence"]].concat());
    assert_eq!(dir.files(), ["check.png", "o.json"]);
}

#[test]
fn a_world_with_nothing_to_solve_is_refused() {
    let dir = Dir::new("solve-empty");
    image::GrayImage::new(64, 32)
        .save(dir.path("sea.png"))
        .unwrap();
    image::GrayImage::from_pixel(64, 32, image::Luma([255]))
        .save(dir.path("land.png"))
        .unwrap();
    let world = fixture(WORLD);
    for (mask, want) in [("sea.png", "is land"), ("land.png", "is sea")] {
        dir.refuse(
            &["solve", &world, "--mask", mask, "-o", "o.json"],
            1,
            &["nothing to solve for", want],
        );
    }
}

/// A file that says where land is, is read, so it is not written over.
#[cfg(feature = "netcdf")]
#[test]
fn a_mask_that_is_read_is_not_written_over() {
    let dir = Dir::new("solve-spare");
    let world = fixture(WORLD);
    let mask = fixture("netcdf/land-binary-mask.nc");
    dir.write("mask.json", fs::read(mask).unwrap());
    dir.refuse(
        &["solve", &world, "--mask", "mask.json", "-o", "mask.json"],
        1,
        &["would be written over"],
    );
}

#[cfg(feature = "netcdf")]
#[test]
fn a_netcdf_file_is_solved_by_its_land_variable() {
    let dir = Dir::new("solve-netcdf");
    let file = fixture("netcdf/land-binary-mask.nc");
    let said = dir.succeed(&["solve", &file, "--trials", "100", "-o", "o.json"]);
    assert!(said.contains("standard_name is land"), "{said}");
    answer(&dir, "o.json");
    let regional = fixture("netcdf/regional.nc");
    let said = dir.succeed(&[
        "solve",
        &regional,
        "--land-var",
        "field",
        "--land-when",
        "> 50",
        "--trials",
        "100",
        "-o",
        "r.json",
    ]);
    assert!(said.contains("does not cover the whole globe"), "{said}");
}

#[test]
fn what_cannot_be_done_is_refused_before_any_work() {
    let dir = Dir::new("solve-refuse");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let solve = ["solve", &world, "--mask", &land];
    let with = |more: &[&'static str]| [&solve[..], more].concat();
    dir.refuse(&with(&["-o", "o.txt"]), 2, &["written as .json"]);
    dir.refuse(&with(&["-o", "o"]), 2, &["written as .json"]);
    dir.refuse(&with(&["-o", "o.json", "--trials", "0"]), 2, &["0"]);
    dir.refuse(&with(&["-o", "no/o.json"]), 1, &["there is no directory"]);
    dir.refuse(
        &with(&["-o", "o.json", "--preview", "check.txt"]),
        2,
        &["must end in"],
    );
    dir.refuse(
        &with(&["-o", "o.json", "--accept-low-confidence"]),
        2,
        &["cannot be used with"],
    );
    dir.write("in.json", fs::read(&world).unwrap());
    dir.refuse(
        &["solve", "in.json", "-o", "in.json"],
        1,
        &["the output is the input"],
    );
}
