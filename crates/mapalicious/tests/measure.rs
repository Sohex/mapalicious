//! The six measures of the tetrahedral rectangle against
//! `tools/reference/measures.py`, which follows great circles on the map step
//! by step, and places its own samples.

use mapalicious::{Detail, LandMask, Measures, Orientation, Survey, TetraRect};
use serde_json::Value;

mod support;

use support::repo_root;

const NAMES: [&str; 6] = [
    "isotropy", "area", "flexion", "skewness", "distance", "cuts",
];

/// What the two samplings leave between them, on either side of 0.001.
const TOLERANCE: [f64; 6] = [5e-4, 5e-4, 3e-3, 2e-3, 3e-3, 1e-6];
/// Over land fewer samples count, and a coast is where they differ.
const LAND_TOLERANCE: [f64; 6] = [1e-3, 1e-3, 3e-3, 2e-3, 3e-3, 2e-3];

fn manifest() -> Value {
    let path = repo_root().join("fixtures/measures/manifest.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn mask(world: &str) -> LandMask {
    let path = repo_root().join(format!("fixtures/testworlds/{world}_land.png"));
    let image = image::open(path).unwrap().into_luma8();
    let land: Vec<bool> = image.as_raw().iter().map(|&v| v >= 128).collect();
    LandMask::from_bools(image.width() as usize, image.height() as usize, &land).unwrap()
}

#[track_caller]
fn agree(got: Measures, want: &Value, tolerance: [f64; 6]) {
    for ((got, name), tolerance) in got.values().into_iter().zip(NAMES).zip(tolerance) {
        let want = want[name].as_f64().unwrap();
        assert!((got - want).abs() < tolerance, "{name}: {got} {want}");
    }
}

#[test]
fn the_whole_globe_and_the_land_are_as_the_python_measures_them() {
    let survey = Survey::with(
        &TetraRect::new(),
        Detail {
            rows: 300,
            directions: 32,
            pairs: 1 << 20,
        },
    );
    let manifest = manifest();
    agree(survey.globe(), &manifest["globe"], TOLERANCE);
    let cases = manifest["land"].as_array().unwrap();
    assert!(cases.len() >= 4);
    for case in cases {
        let q: Vec<f64> = case["quaternion"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        let q = Orientation::new(q[0], q[1], q[2], q[3]).unwrap();
        let mask = mask(case["world"].as_str().unwrap());
        let share = case["share"].as_f64().unwrap();
        assert!((mask.land_fraction() - share).abs() < 1e-12);
        let got = survey.land(&mask, &[q])[0].unwrap();
        agree(got, case, LAND_TOLERANCE);
    }
}
