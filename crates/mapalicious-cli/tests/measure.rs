//! `mapalicious measure`, as a user runs it. The numbers are those of
//! `tools/reference/measures.py`.

use assert_cmd::Command;
use serde_json::Value;

mod dir;
use dir::{Dir, fixture};

const NAMES: [&str; 6] = [
    "isotropy", "area", "flexion", "skewness", "distance", "cuts",
];

const WORLD: &str = "testworlds/vesper.jpg";
const LAND: &str = "testworlds/vesper_land.png";

fn manifest() -> Value {
    let text = std::fs::read_to_string(fixture("measures/manifest.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// What the command printed, and what it said beside it.
#[track_caller]
fn measure(dir: &Dir, args: &[&str]) -> (String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_mapalicious"))
        .current_dir(&dir.0)
        .arg("measure")
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{args:?}: {said}");
    (String::from_utf8(out.stdout).unwrap(), said)
}

#[track_caller]
fn agree(got: &Value, want: &Value) {
    for name in NAMES {
        let (got, want) = (got[name].as_f64().unwrap(), want[name].as_f64().unwrap());
        assert!((got - want).abs() < 4e-3, "{name}: {got} {want}");
    }
}

/// The published orientation of the Vesper world, and what the Python makes of
/// its land there.
fn published() -> (String, Value) {
    let case = manifest()["land"][1].clone();
    assert_eq!(case["world"], "vesper");
    let q: Vec<String> = case["quaternion"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap().to_string())
        .collect();
    (q.join(","), case)
}

#[test]
fn the_whole_globe_needs_no_input() {
    let dir = Dir::new("measure-globe");
    let (printed, said) = measure(&dir, &["--json"]);
    assert_eq!(said, "");
    let value: Value = serde_json::from_str(&printed).unwrap();
    assert_eq!(value["projection"], "tetra-rect");
    agree(&value["globe"], &manifest()["globe"]);
    assert_eq!(value.get("land"), None);
    assert_eq!(value.get("quaternion"), None);
    // The sum of the squares of the Python's six, each over the published
    // equirectangular map's.
    let usual = [0.51, 0.41, 0.64, 0.60, 0.449, 0.25];
    let sum: f64 = NAMES
        .iter()
        .zip(usual)
        .map(|(name, usual)| (manifest()["globe"][name].as_f64().unwrap() / usual).powi(2))
        .sum();
    assert!((value["globe"]["sum"].as_f64().unwrap() - sum).abs() < 0.03);
    assert_eq!(dir.files(), [] as [String; 0]);
}

#[test]
fn a_table_has_the_land_under_the_globe() {
    let dir = Dir::new("measure-table");
    let (world, land) = (fixture(WORLD), fixture(LAND));
    let (quat, want) = published();
    let (printed, said) = measure(
        &dir,
        &[&world, "--mask", &land, &format!("--quaternion={quat}")],
    );
    assert!(said.contains("land from the mask"), "{said}");
    assert!(!said.contains("rest position"), "{said}");
    let row = |name: &str| -> Vec<f64> {
        let line = printed.lines().find(|l| l.starts_with(name)).unwrap();
        line[name.len()..]
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect()
    };
    let heads: Vec<&str> = printed.lines().next().unwrap().split_whitespace().collect();
    assert_eq!(heads, NAMES);
    for (name, want) in [("whole globe", &manifest()["globe"]), ("land only", &want)] {
        let got = row(name);
        assert_eq!(got.len(), 6);
        for (got, head) in got.iter().zip(NAMES) {
            let want = want[head].as_f64().unwrap();
            assert!((got - want).abs() < 4e-3, "{name} {head}: {got} {want}");
        }
    }
    for part in [
        "Less is better",
        "great circles",
        "Goldberg and Gott weigh them come to 6.3",
        "Land only:",
    ] {
        assert!(printed.contains(part), "{part}: {printed}");
    }
    let (alone, _) = measure(&dir, &[]);
    assert!(!alone.contains("land only") && !alone.contains("Land only"));
}

#[test]
fn an_orientation_file_is_measured_as_its_quaternion() {
    let dir = Dir::new("measure-file");
    let land = fixture(LAND);
    let (quat, want) = published();
    dir.write(
        "o.json",
        format!(
            r#"{{"version": 1, "projection": "tetra-rect", "mesh": "n16-w0.5-smooth",
                "quaternion": [{quat}]}}"#
        ),
    );
    // A mask picture serves as the input too: black and white, it is all told.
    let (printed, _) = measure(
        &dir,
        &[&land, "--mask", &land, "--orientation", "o.json", "--json"],
    );
    let value: Value = serde_json::from_str(&printed).unwrap();
    agree(&value["land"], &want);
    agree(&value["globe"], &manifest()["globe"]);
    for (got, want) in value["quaternion"]
        .as_array()
        .unwrap()
        .iter()
        .zip(want["quaternion"].as_array().unwrap())
    {
        assert!((got.as_f64().unwrap() - want.as_f64().unwrap()).abs() < 1e-12);
    }
}

#[test]
fn without_an_orientation_the_globe_is_at_rest() {
    let dir = Dir::new("measure-rest");
    let land = fixture(LAND);
    let (printed, said) = measure(&dir, &[&land, "--mask", &land, "--json"]);
    assert!(said.contains("rest position"), "{said}");
    let value: Value = serde_json::from_str(&printed).unwrap();
    agree(&value["land"], &manifest()["land"][0]);
}

#[test]
fn what_says_nothing_without_an_input_is_refused() {
    let dir = Dir::new("measure-usage");
    let land = fixture(LAND);
    for args in [
        &["--mask", land.as_str()][..],
        &["--quaternion", "1,0,0,0"],
        &["--orientation", "o.json"],
        &["--sea-level", "3"],
        &["--center-lon", "3"],
        &["--var", "x"],
    ] {
        dir.refuse(&[&["measure"], args].concat(), 2, &["<INPUT>"]);
    }
    dir.refuse(
        &["measure", &land, "--orientation", "none.json"],
        1,
        &["none.json"],
    );
    // A picture of one colour gives a mask that is not to be trusted.
    image::GrayImage::from_pixel(64, 32, image::Luma([90]))
        .save(dir.path("plain.png"))
        .unwrap();
    dir.refuse(&["measure", "plain.png"], 1, &["nothing is measured"]);
    image::GrayImage::from_pixel(64, 32, image::Luma([0]))
        .save(dir.path("sea.png"))
        .unwrap();
    dir.refuse(
        &["measure", &land, "--mask", "sea.png"],
        1,
        &["too little land to measure"],
    );
}

/// A wide map is measured by its own places and cuts, whether a file or the
/// command line says it is wide.
#[test]
fn a_wide_map_is_measured_as_the_file_or_the_options_say() {
    let dir = Dir::new("measure-wide");
    let land = fixture(LAND);
    dir.write(
        "o.json",
        r#"{"version": 1, "projection": "tetra-rect", "mesh": "n16-w0.5-smooth",
            "frame": "wide", "slide": 0.3125, "quaternion": [0.4, -0.3, 0.7, 0.2]}"#,
    );
    let of = |how: &[&str]| {
        let args = [&[&land, "--mask", &land, "--json"][..], how].concat();
        let (printed, _) = measure(&dir, &args);
        serde_json::from_str::<Value>(&printed).unwrap()
    };
    let by_hand = [
        "--quaternion",
        "0.4,-0.3,0.7,0.2",
        "--frame",
        "wide",
        "--slide",
        "0.3125",
    ];
    let filed = of(&["--orientation", "o.json"]);
    assert_eq!(filed, of(&by_hand));
    // The same map in another frame: its distances differ, its shapes hardly.
    let classic = of(&["--quaternion", "0.4,-0.3,0.7,0.2"]);
    let number = |v: &Value, name: &str| v["globe"][name].as_f64().unwrap();
    assert!((number(&filed, "isotropy") - number(&classic, "isotropy")).abs() < 5e-3);
    assert!((number(&filed, "area") - number(&classic, "area")).abs() < 5e-3);
    // Places far apart come further apart on the longer map.
    assert!(number(&filed, "distance") > number(&classic, "distance") + 0.03);
}
