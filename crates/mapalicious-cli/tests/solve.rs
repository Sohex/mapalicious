//! `mapalicious solve`, as a user runs it. The searches are kept short with
//! `--trials`.

use std::fs;

use mapalicious::{LandMask, Orientation, Samples, Solver, TetraRect};
use serde_json::Value;

mod dir;
use dir::{Dir, fixture};

/// The orientation and scores of a file, and the slide if its frame is wide.
fn answer(dir: &Dir, name: &str) -> (Orientation, [f64; 3], Option<f64>) {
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
    let slide = value["slide"].as_f64();
    assert_eq!(value["frame"].as_str(), slide.map(|_| "wide"));
    (
        Orientation::new(q[0], q[1], q[2], q[3]).unwrap(),
        score,
        slide,
    )
}

/// The same picture upside down, as `solve` may give it: half a turn of the
/// globe under the map and, in the wide frame, another slide.
fn upside_down(q: Orientation, slide: f64) -> (Orientation, f64) {
    let over = (0.5 - slide).rem_euclid(2.0);
    let (x, y) = if over < 1.0 { (1.0, 0.0) } else { (0.0, 1.0) };
    let half = Orientation::new(0.0, x, y, 0.0).unwrap();
    (half.then(q), over % 1.0)
}

/// The exact score of an orientation on the world of a fixture mask, in the
/// frame that `slide` tells of. A wide answer is the one the judge found, at
/// the slide it found, or that turned upside down.
fn scored(mask: &str, q: Orientation, slide: Option<f64>) -> [f64; 3] {
    let image = image::open(fixture(mask)).unwrap().into_luma8();
    let land: Vec<bool> = image.as_raw().iter().map(|&v| v >= 128).collect();
    let mask =
        LandMask::from_bools(image.width() as usize, image.height() as usize, &land).unwrap();
    let samples = Samples::dense(&TetraRect::new());
    let solver = Solver::new(&mask, &samples).unwrap();
    let score = match slide {
        None => solver.score(q),
        Some(want) => {
            let (score, slide) = solver.score_wide(q).unwrap();
            if slide.get().to_bits() == want.to_bits() {
                score
            } else {
                let (back, was) = upside_down(q, want);
                let (score, slide) = solver.score_wide(back).unwrap();
                assert_eq!(slide.get().to_bits(), was.to_bits(), "{want}");
                score
            }
        }
    };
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
        "missized land: ",
        "limits",
        "wrote o.json",
        "solved",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let (q, score, slide) = answer(&dir, "o.json");
    // What is written and what is said are the exact scores of the orientation.
    for (got, want) in score.iter().zip(scored(LAND, q, slide)) {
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

/// A world whose answer `auto` puts in the wide frame.
const FRAMED_WORLD: &str = "testworlds/synth-political.png";
const FRAMED_LAND: &str = "testworlds/synth-political_land.png";

fn value(dir: &Dir, name: &str) -> Value {
    serde_json::from_slice(&fs::read(dir.path(name)).unwrap()).unwrap()
}

/// The file says which frame was solved for, and `render` and `measure` follow
/// it as they do the same said on the command line.
#[test]
fn a_frame_is_solved_for_written_and_followed() {
    let dir = Dir::new("solve-frame");
    let (world, land) = (fixture(FRAMED_WORLD), fixture(FRAMED_LAND));
    let solve = |frame: &[&str], out: &str| {
        let args = [
            &[
                "solve", &world, "--mask", &land, "--trials", "2000", "-o", out,
            ][..],
            frame,
        ]
        .concat();
        dir.succeed(&args)
    };
    let auto = solve(&[], "auto.json");
    let wide = solve(&["--frame", "wide"], "wide.json");
    let classic = solve(&["--frame", "classic"], "classic.json");
    solve(&["--frame", "auto"], "asked.json");
    let read = |name: &str| fs::read(dir.path(name)).unwrap();
    assert_eq!(read("auto.json"), read("asked.json"));
    assert_eq!(read("auto.json"), read("wide.json"));
    assert!(auto.contains("the wide frame, slid "), "{auto}");
    assert!(wide.contains("the wide frame, slid "), "{wide}");
    assert!(!classic.contains("wide frame"), "{classic}");

    let file = value(&dir, "wide.json");
    assert_eq!(file["frame"], "wide");
    let slide = file["slide"].as_f64().unwrap();
    assert!((0.0..2.0).contains(&slide), "{slide}");
    assert!(wide.contains(&format!("slid {slide}")), "{wide}");
    assert_eq!(value(&dir, "classic.json").get("frame"), None);
    assert_eq!(value(&dir, "classic.json").get("slide"), None);

    let q: Vec<String> = file["quaternion"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap().to_string())
        .collect();
    let (q, slide) = (q.join(","), slide.to_string());
    let by_hand = ["--quaternion", &q, "--frame", "wide", "--slide", &slide];
    let draw = |how: &[&str], out: &str| {
        let args = [&["render", &world, "--width", "600", "-o", out][..], how].concat();
        dir.succeed(&args);
        dir.picture(out)
    };
    let followed = draw(&["--orientation", "wide.json"], "a.png");
    // 2 by sqrt(3)/2.
    assert_eq!(followed.dimensions(), (600, 260));
    assert_eq!(followed, draw(&by_hand, "b.png"));
    let elsewhere = ["--quaternion", &q, "--frame", "wide"];
    assert_ne!(followed, draw(&elsewhere, "c.png"));
    let square = draw(&["--quaternion", &q, "--frame", "classic"], "d.png");
    assert_eq!(square.dimensions(), (600, 346));
    assert_eq!(square, draw(&["--quaternion", &q], "e.png"));
}

/// `render --all` gives the frame to the one map that has frames.
#[test]
fn a_frame_with_all_is_for_the_tetrahedral_rectangle() {
    let dir = Dir::new("frame-all");
    let world = fixture(WORLD);
    dir.succeed(&[
        "render", &world, "--all", "--frame", "wide", "--width", "200", "-o", "map.png",
    ]);
    assert_eq!(dir.picture("map-tetra-rect.png").dimensions(), (200, 87));
    assert_eq!(dir.files().len(), 7);
}

#[test]
fn a_bad_frame_or_slide_is_refused() {
    let dir = Dir::new("frame-refused");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let solve = ["solve", &world, "--mask", &land, "-o", "o.json"];
    let render = ["render", &world, "-o", "map.png"];
    let refused = |start: &[&str], rest: &[&str], want: &str| {
        dir.refuse(&[start, rest].concat(), 2, &[want]);
    };
    refused(&solve, &["--frame", "tall"], "tall");
    refused(
        &solve,
        &["--frame", "wide", "--projection", "lambert"],
        "--frame is for tetra-rect; lambert has no frames",
    );
    refused(&render, &["--frame", "auto"], "auto");
    refused(
        &render,
        &["--frame", "wide", "--projection", "butterfly"],
        "--frame is for tetra-rect",
    );
    refused(
        &render,
        &["--frame", "classic", "--slide", "0.5"],
        "the classic frame does not slide",
    );
    refused(&render, &["--slide", "0.5"], "--frame");
    for bad in ["2", "-0.1", "nan", "inf", "half"] {
        refused(
            &render,
            &["--frame", "wide", "--slide", bad],
            "at least 0 and less than 2",
        );
    }
    dir.write(
        "o.json",
        r#"{"version": 1, "projection": "tetra-rect", "mesh": "n16-w0.5-smooth",
            "quaternion": [1, 0, 0, 0]}"#,
    );
    let file = ["--orientation", "o.json"];
    refused(
        &render,
        &[&file[..], &["--frame", "wide"]].concat(),
        "cannot be used with",
    );
    let measure = ["measure", &world, "--mask", &land];
    refused(
        &measure,
        &["--frame", "wide", "--projection", "lambert"],
        "--frame is for tetra-rect",
    );
    refused(
        &measure,
        &[&file[..], &["--frame", "wide"]].concat(),
        "cannot be used with",
    );
    dir.write(
        "o.json",
        r#"{"version": 1, "projection": "tetra-rect", "mesh": "n16-w0.5-smooth",
            "frame": "tall", "quaternion": [1, 0, 0, 0]}"#,
    );
    dir.refuse(
        &[&render[..], &file[..]].concat(),
        1,
        &["frame \"tall\" is not supported"],
    );
}

/// A tighter limit on missized land is met, said and written down.
#[test]
fn the_limit_on_missized_land_can_be_chosen() {
    let dir = Dir::new("solve-missized");
    let (world, land) = (fixture(FRAMED_WORLD), fixture(FRAMED_LAND));
    let solve = |more: &[&str], out: &str| {
        let args = [
            &[
                "solve", &world, "--mask", &land, "--trials", "2000", "-o", out,
            ][..],
            more,
        ]
        .concat();
        dir.succeed(&args)
    };
    let usual = solve(&[], "usual.json");
    solve(&["--max-missized", "9"], "nine.json");
    let read = |name: &str| fs::read(dir.path(name)).unwrap();
    assert_eq!(read("usual.json"), read("nine.json"));
    assert!(usual.contains("within the limits: at most"), "{usual}");
    let file = value(&dir, "usual.json");
    assert_eq!(file["score"]["max_missized"], 0.09);
    assert_eq!(file["score"]["missized_scope"], "local");
    // Or the tighter one below would say nothing.
    assert!(file["score"]["misscaled_local"].as_f64().unwrap() > 0.06);

    let tight = solve(&["--max-missized", "6"], "six.json");
    let want = "within the limits: at most 11% of the cut on land and 6% missized land in the \
                worst area";
    assert!(tight.contains(want), "{tight}");
    let file = value(&dir, "six.json");
    let worst = file["score"]["misscaled_local"].as_f64().unwrap();
    assert!(worst <= 0.06, "{worst}");
    assert_eq!(file["score"]["max_missized"], 0.06);

    // All the land has a default of its own, 3.
    let land = solve(&["--missized-scope", "global"], "land.json");
    solve(
        &["--missized-scope", "global", "--max-missized", "3"],
        "three.json",
    );
    assert_eq!(read("land.json"), read("three.json"));
    assert!(land.contains("3% missized land overall"), "{land}");
    assert_eq!(value(&dir, "land.json")["score"]["max_missized"], 0.03);
    dir.succeed(&[
        "render",
        &world,
        "--width",
        "200",
        "--orientation",
        "six.json",
        "-o",
        "map.png",
    ]);
}

/// A limit on the worst area is met, said and written down with what it is of,
/// and the file draws, as one from before these were recorded does.
#[test]
fn the_limit_can_be_on_the_worst_area() {
    let dir = Dir::new("solve-local");
    let world = fixture("testworlds/earth-natural-earth.jpg");
    let land = fixture("testworlds/earth-natural-earth_land.png");
    let solve = |more: &[&str], out: &str| {
        let args = [
            &[
                "solve", &world, "--mask", &land, "--trials", "2000", "-o", out,
            ][..],
            more,
        ]
        .concat();
        dir.succeed(&args)
    };
    let on_land = solve(&["--missized-scope", "global"], "land.json");
    let file = value(&dir, "land.json");
    assert_eq!(file["score"]["missized_scope"], "global");
    // All the land is within 3, and one corner far over 7, or the other
    // limit would say nothing.
    let overall = file["score"]["misscaled"].as_f64().unwrap();
    let worst = file["score"]["misscaled_local"].as_f64().unwrap();
    assert!(overall <= 0.03 && worst > 0.18, "{overall} {worst}");
    let said = format!(
        "missized land: {:.1}% overall, {:.1}% in the worst area",
        overall * 100.0,
        worst * 100.0
    );
    assert!(on_land.contains(&said), "{said}: {on_land}");

    // A number alone is a share of the worst area.
    let corner = solve(&["--max-missized", "7"], "local.json");
    let want = "within the limits: at most 11% of the cut on land and 7% missized land in the \
                worst area";
    assert!(corner.contains(want), "{corner}");
    let mut file = value(&dir, "local.json");
    assert_eq!(file["score"]["missized_scope"], "local");
    assert_eq!(file["score"]["max_missized"], 0.07);
    assert!(file["score"]["misscaled_local"].as_f64().unwrap() <= 0.07);

    let render = |from: &str, to: &str| {
        dir.succeed(&[
            "render",
            &world,
            "--width",
            "200",
            "--orientation",
            from,
            "-o",
            to,
        ]);
        fs::read(dir.path(to)).unwrap()
    };
    let drawn = render("local.json", "new.png");
    let score = file["score"].as_object_mut().unwrap();
    for name in [
        "misscaled_local",
        "missized_scope",
        "max_missized",
        "priority",
    ] {
        assert!(score.remove(name).is_some());
    }
    dir.write("old.json", file.to_string());
    assert_eq!(render("old.json", "old.png"), drawn);
}

/// The priority is said in words and written down, and shapes is the default.
#[test]
fn the_priority_can_be_chosen() {
    let dir = Dir::new("solve-priority");
    let (world, land) = (fixture(FRAMED_WORLD), fixture(FRAMED_LAND));
    let solve = |more: &[&str], out: &str| {
        let args = [
            &[
                "solve", &world, "--mask", &land, "--trials", "2000", "-o", out,
            ][..],
            more,
        ]
        .concat();
        dir.succeed(&args)
    };
    let usual = solve(&[], "usual.json");
    solve(&["--priority", "shapes"], "shapes.json");
    let read = |name: &str| fs::read(dir.path(name)).unwrap();
    assert_eq!(read("usual.json"), read("shapes.json"));
    assert!(usual.contains("true shapes first"), "{usual}");
    assert_eq!(value(&dir, "usual.json")["score"]["priority"], "shapes");

    let cuts = solve(&["--priority", "cuts"], "cuts.json");
    assert!(cuts.contains("fewest cuts first"), "{cuts}");
    assert!(!cuts.contains("true shapes"), "{cuts}");
    assert_eq!(value(&dir, "cuts.json")["score"]["priority"], "cuts");
    dir.succeed(&[
        "render",
        &world,
        "--width",
        "200",
        "--orientation",
        "cuts.json",
        "-o",
        "map.png",
    ]);
}

/// `--all` gives the limit to the one map that has it, and no other projection
/// takes it.
#[test]
fn the_limit_is_for_the_tetrahedral_rectangle() {
    let dir = Dir::new("missized-all");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let solve = ["solve", &world, "--mask", &land, "-o", "o.json"];
    let all = ["--trials", "40", "--all", "--max-missized", "2"];
    dir.succeed(&[&solve[..], &all].concat());
    assert_eq!(
        value(&dir, "o-tetra-rect.json")["score"]["max_missized"],
        0.02
    );
    assert_eq!(
        value(&dir, "o-lambert.json")["score"].get("max_missized"),
        None
    );
    assert_eq!(
        value(&dir, "o-dymaxion.json")["score"].get("max_missized"),
        None
    );
    let refused = |rest: &[&str], want: &str| {
        dir.refuse(&[&solve[..], rest].concat(), 2, &[want]);
    };
    refused(
        &["--max-missized", "1", "--projection", "lambert"],
        "--max-missized is for tetra-rect",
    );
    refused(
        &["--max-missized", "1", "--projection", "dymaxion"],
        "--max-missized is for tetra-rect",
    );
    refused(
        &["--priority", "cuts", "--projection", "lambert"],
        "--priority is for tetra-rect",
    );
    refused(
        &["--missized-scope", "local", "--projection", "lambert"],
        "--missized-scope is for tetra-rect",
    );
    refused(
        &["--missized-scope", "globe"],
        "possible values: local, global",
    );
    refused(&["--max-missized", "0.03"], "give 3");
    for bad in ["-1", "nan", "100", "3%"] {
        refused(&["--max-missized", bad], "from 0.1 to 50");
    }
}
