//! The NetCDF reader, against the samples' manifest and against small files made
//! here to reach what the samples do not.

#![cfg(feature = "netcdf")]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use mapalicious_cli::netcdf::{Dataset, FoundBy, Grid, Spacing, spacing};
use mapalicious_cli::{Failure, Selection};
use serde_json::Value;

mod cdf;
use cdf::{Att, Data, Var, cdf};

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/netcdf")
}

fn manifest() -> serde_json::Map<String, Value> {
    let text = std::fs::read_to_string(samples().join("manifest.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&text).unwrap();
    manifest["files"].as_object_mut().unwrap().clone()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

fn optional(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn selection(options: &Value) -> Selection {
    Selection {
        var: optional(&options["var"]),
        at: options["at"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, index)| (name.clone(), index.as_u64().unwrap()))
            .collect(),
        lat_var: optional(&options["lat_var"]),
        lon_var: optional(&options["lon_var"]),
    }
}

fn open(name: &str) -> Result<Dataset, Failure> {
    Dataset::open(&samples().join(name))
}

fn message(failure: &Failure) -> String {
    failure.to_string().replace('\n', " ")
}

/// The reason the manifest gives, as this reader words it.
fn reason(entry: &Value) -> &str {
    match text(&entry["reason"]) {
        // Which variable is land is not asked here, only which to take.
        "two land variables" => "several variables can be drawn",
        reason => reason,
    }
}

/// How far apart two longitudes are.
fn apart(a: f64, b: f64) -> f64 {
    ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs()
}

/// The cell at a place, if the grid has one there.
fn cell(grid: &Grid, lat: f64, lon: f64) -> Option<usize> {
    let row = grid
        .lat
        .values
        .iter()
        .position(|&v| (v - lat).abs() < 1e-4)?;
    let column = grid.lon.values.iter().position(|&v| apart(v, lon) < 1e-4)?;
    Some(row * grid.lon.values.len() + column)
}

fn check_axis(name: &str, axis: &mapalicious_cli::netcdf::Axis, want: &Value) {
    assert_eq!(axis.variable, text(&want["variable"]), "{name}");
    assert_eq!(axis.dimension, text(&want["dimension"]), "{name}");
    let found = match text(&want["found_by"]) {
        "cf" => FoundBy::Cf,
        "name" => FoundBy::Name,
        "override" => FoundBy::Override,
        other => panic!("{name}: found by {other}"),
    };
    assert_eq!(axis.found_by, found, "{name} {}", axis.variable);
    let values = &axis.values;
    assert_eq!(
        values.len() as u64,
        want["count"].as_u64().unwrap(),
        "{name}"
    );
    for (got, want) in [
        (values[0], &want["first"]),
        (values[values.len() - 1], &want["last"]),
    ] {
        assert!((got - number(want)).abs() < 1e-5, "{name}: {got} {want}");
    }
}

fn check_grid(name: &str, grid: &Grid, entry: &Value) {
    assert_eq!(grid.name, text(&entry["variable"]), "{name}");
    // The manifest gives no units for this one, though the generator writes "1"
    // on the variable.
    let units = if name == "land-trap.nc" {
        Some("1".to_owned())
    } else {
        optional(&entry["units"])
    };
    assert_eq!(grid.units, units, "{name}");
    check_axis(name, &grid.lat, &entry["axes"]["lat"]);
    check_axis(name, &grid.lon, &entry["axes"]["lon"]);
    let cells = grid.lat.values.len() * grid.lon.values.len();
    assert_eq!(grid.values.len(), cells, "{name}");
    assert_eq!(grid.missing.len(), cells, "{name}");
    for (value, &missing) in grid.values.iter().zip(&grid.missing) {
        assert_eq!(value.is_nan(), missing, "{name}");
    }
    let gaussian = spacing(&grid.lat.values, false) == Spacing::Gaussian;
    let even = matches!(spacing(&grid.lat.values, false), Spacing::Even(_));
    match text(&entry["axes"]["lat"]["spacing"]) {
        "gaussian" => assert!(gaussian, "{name}"),
        "even" => assert!(even, "{name}"),
        other => panic!("{name}: spacing {other}"),
    }

    let tolerance = number(&entry["tolerance"]);
    for point in entry["points"].as_array().unwrap() {
        let at = cell(grid, number(&point["lat"]), number(&point["lon"]));
        let what = format!("{name} {point}");
        if point["outside"].as_bool() == Some(true) {
            assert_eq!(at, None, "{what}");
            continue;
        }
        let at = at.expect(&what);
        if point["missing"].as_bool() == Some(true) {
            assert!(grid.missing[at], "{what}: {}", grid.values[at]);
        } else {
            let got = grid.values[at];
            assert!(
                (got - number(&point["value"])).abs() <= tolerance,
                "{what}: {got}"
            );
        }
    }
}

#[test]
fn every_sample_comes_out_as_the_manifest_says() {
    let files = manifest();
    let mut outcomes = BTreeSet::new();
    for (name, entry) in &files {
        let outcome = text(&entry["outcome"]);
        outcomes.insert(outcome.to_owned());
        let plain = open(name).and_then(|file| file.read(&Selection::default()));
        match outcome {
            "draws" => check_grid(name, &plain.expect(name), entry),
            "needs-choice" => {
                let failure = plain.expect_err(name);
                assert_eq!(failure.status(), 2, "{name}: {failure}");
                let said = message(&failure);
                assert!(said.contains(reason(entry)), "{name}: {said}");
                for candidate in entry["candidates"].as_array().into_iter().flatten() {
                    assert!(said.contains(text(candidate)), "{name}: {said}");
                }
                let chosen = selection(&entry["options"]);
                let grid = open(name).unwrap().read(&chosen).expect(name);
                check_grid(name, &grid, entry);
            }
            "unsupported" | "invalid" => {
                let failure = plain.expect_err(name);
                assert_eq!(failure.status(), 1, "{name}: {failure}");
                let said = message(&failure);
                assert!(said.contains(reason(entry)), "{name}: {said}");
            }
            other => panic!("{name}: outcome {other}"),
        }
    }
    assert_eq!(outcomes.len(), 4, "{outcomes:?}");
    assert_eq!(
        files.len(),
        std::fs::read_dir(samples()).unwrap().count() - 1
    );
}

#[test]
fn the_same_field_in_every_layout_is_read_alike() {
    let files = manifest();
    let base = open("base.nc")
        .unwrap()
        .read(&Selection::default())
        .unwrap();
    let mut other_places = Vec::new();
    let mut compared = 0;
    for (name, entry) in &files {
        if entry["quantity"] != "field" || entry["outcome"] == "unsupported" {
            continue;
        }
        let chosen = selection(&entry["options"]);
        let grid = open(name).unwrap().read(&chosen).expect(name);
        // Slice `t, k` of extra dimensions has this added.
        let at = |dimension: &str| entry["options"]["at"][dimension].as_f64().unwrap_or(0.0);
        let added = 1000.0 * at("time") + 100.0 * at("level");
        // A packed file holds the field to the nearest step.
        let tolerance = entry["step"].as_f64().map_or(0.0, |s| s / 2.0) + 3e-4;
        let columns = grid.lon.values.len();
        let shared = grid.lat.values.iter().all(|&lat| {
            grid.lon
                .values
                .iter()
                .all(|&lon| cell(&base, lat, lon).is_some())
        });
        if !shared {
            other_places.push(name.as_str());
            continue;
        }
        for (i, (&value, &missing)) in grid.values.iter().zip(&grid.missing).enumerate() {
            let (lat, lon) = (grid.lat.values[i / columns], grid.lon.values[i % columns]);
            if !missing {
                let want = base.values[cell(&base, lat, lon).unwrap()] + added;
                assert!((value - want).abs() <= tolerance, "{name} {lat} {lon}");
            }
        }
        compared += 1;
    }
    // Their latitudes or longitudes are not the reference's.
    assert_eq!(
        other_places,
        ["lat-gaussian.nc", "lat-poles.nc", "lon-cyclic.nc"]
    );
    assert!(compared > 20, "{compared}");
}

#[test]
fn every_way_of_marking_missing_data_marks_the_same_cells() {
    let holes = |name: &str| {
        open(name)
            .unwrap()
            .read(&Selection::default())
            .unwrap()
            .missing
    };
    let first = holes("missing-fillvalue.nc");
    assert!(first.iter().filter(|&&m| m).count() > 10);
    for name in [
        "missing-missingvalue.nc",
        "missing-both.nc",
        "missing-nan.nc",
        "missing-nan-fillvalue.nc",
        "unsigned-byte.nc",
    ] {
        assert_eq!(holes(name), first, "{name}");
    }
}

#[test]
fn categories_come_with_their_meanings() {
    let grid = open("land-classes.nc")
        .unwrap()
        .read(&Selection::default())
        .unwrap();
    let flags: Vec<(f64, &str)> = grid.flags.iter().map(|(v, m)| (*v, m.as_str())).collect();
    assert_eq!(
        flags,
        [(0.0, "ocean"), (1.0, "land"), (2.0, "inland_water")]
    );
    assert_eq!(grid.long_name.as_deref(), Some("surface type"));
}

fn describe(name: &str, selection: &Selection) -> String {
    open(name).unwrap().describe(selection).unwrap()
}

/// The text with its folding undone.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[track_caller]
fn has(text: &str, parts: &[&str]) {
    let flat = flat(text);
    for part in parts {
        assert!(flat.contains(part), "no {part:?} in\n{text}");
    }
}

#[test]
fn every_sample_is_described_within_80_columns() {
    for (name, entry) in &manifest() {
        if entry["outcome"] == "invalid" {
            continue;
        }
        let said = describe(name, &Selection::default());
        assert!(said.lines().all(|l| l.chars().count() <= 80), "{said}");
        let drawable = entry["outcome"] != "unsupported" && name != "axes-override.nc";
        let listed = said.lines().any(|l| l == "      can be drawn");
        assert_eq!(listed, drawable, "{name}\n{said}");
        assert_eq!(said.contains("not supported yet"), drawable, "{name}");
        let Some(order) = entry["axes"]["order"].as_array() else {
            continue;
        };
        // The dimensions, in the order the variable has them.
        let line = said
            .lines()
            .find(|l| l.starts_with(&format!("  {} (", text(&entry["variable"]))))
            .expect(name);
        let places: Vec<usize> = order
            .iter()
            .map(|d| {
                line.find(&format!("{} ", text(d)))
                    .unwrap_or_else(|| panic!("{name}: {line}"))
            })
            .collect();
        assert!(places.is_sorted(), "{name}: {line}");
        for extra in entry["extra_dimensions"].as_array().into_iter().flatten() {
            let size = extra["size"].as_u64().unwrap();
            let plural = if size == 1 { "" } else { "s" };
            has(
                &said,
                &[&format!("{}, {size} value{plural}", text(&extra["name"]))],
            );
        }
    }
}

#[test]
fn a_description_says_what_was_found() {
    let said = describe("extra-dims.nc", &Selection::default());
    has(
        &said,
        &[
            "Format: NetCDF classic (CDF-1)",
            "time (time 3), units days since 2000-01-01 coordinate",
            "field (time 3, level 2, lat 36, lon 72), units K synthetic field can be drawn",
            "Axes: latitude: lat, by its CF attributes, 36 values",
            "87.5 to -87.5, every 5 degrees; pole to pole",
            "longitude: lon, by its CF attributes, 72 values",
            "-177.5 to 177.5, every 5 degrees; all the way round",
            "time, 3 values: 0 to 59 (days since 2000-01-01); --at time=0 to time=2",
            "level, 2 values: 1000 to 500 (hPa); --at level=0 to level=1",
            "To take one grid, also give: --var NAME, one of field, other_time",
            "level (level 2), units hPa",
            "--at time=N, N from 0 to 2 --at level=N, N from 0 to 1",
        ],
    );
    assert!(!said.contains("Selected"), "{said}");
    // Sections are set apart.
    for title in [
        "Variables:",
        "Axes:",
        "Other dimensions:",
        "To take one grid",
    ] {
        assert!(said.contains(&format!("\n\n{title}")), "{title}\n{said}");
    }
    // Nothing need be chosen, and nothing was asked about.
    let said = describe("base.nc", &Selection::default());
    assert!(
        !said.contains("Selected") && !said.contains("To take"),
        "{said}"
    );

    let said = describe("real-ncep-land.nc", &Selection::default());
    has(
        &said,
        &[
            "NetCDF-4, classic model",
            "94 values",
            "Gaussian latitudes; pole to pole",
            "time, 1 value: 1621680 (hours since 1800-01-01 00:00:0.0); chosen without asking",
            "time_bnds (time 1, nbnds 2) cannot be drawn: not on the latitude and longitude",
        ],
    );
    assert!(!said.contains("To take"), "{said}");

    has(
        &describe("regional.nc", &Selection::default()),
        &["not as far as both poles", "only part of the way round"],
    );
    has(
        &describe("real-vesper-classification.nc", &Selection::default()),
        &["Format: NetCDF-4 Variables", "lat, by its name"],
    );
    has(
        &describe("format-cdf5.nc", &Selection::default()),
        &["NetCDF 64-bit data (CDF-5)"],
    );
    has(
        &describe("format-64bit-offset.nc", &Selection::default()),
        &["NetCDF 64-bit offset (CDF-2)"],
    );
    let named = Selection {
        lat_var: Some("coord_1".to_owned()),
        lon_var: Some("coord_2".to_owned()),
        ..Selection::default()
    };
    has(
        &describe("axes-override.nc", &named),
        &["coord_1, as you named it", "can be drawn"],
    );
    has(
        &describe("axes-override.nc", &Selection::default()),
        &[
            "Nothing in this file can be drawn.",
            "Name them with --lat-var and --lon-var.",
            "One-dimensional: coord_1, coord_2",
        ],
    );
    let said = describe("axes-override.nc", &Selection::default());
    assert!(
        said.contains("\nOne-dimensional: coord_1, coord_2\n"),
        "{said}"
    );
}

#[test]
fn a_selection_is_summed_up() {
    let chosen = Selection {
        var: Some("field".to_owned()),
        at: vec![("time".to_owned(), 2), ("level".to_owned(), 1)],
        ..Selection::default()
    };
    // The field runs between these, and has 2100 added.
    let grid = open("extra-dims.nc").unwrap().read(&chosen).unwrap();
    let low = grid.values.iter().copied().fold(f64::MAX, f64::min);
    let said = describe("extra-dims.nc", &chosen);
    has(
        &said,
        &[
            "Selected: field at time=2 level=1 values from",
            "0 of 2592 cells missing",
        ],
    );
    has(&said, &[&format!("values from {low:.4}")]);
    assert!(!said.contains("To take"), "{said}");

    let classes = Selection {
        var: Some("surface_class".to_owned()),
        ..Selection::default()
    };
    has(
        &describe("land-classes.nc", &classes),
        &[
            "Selected: surface_class values from 0 to 2",
            "0 means ocean 1 means land 2 means inland_water",
        ],
    );

    let holes = Selection {
        var: Some("field".to_owned()),
        ..Selection::default()
    };
    let grid = open("missing-nan.nc").unwrap().read(&holes).unwrap();
    let missing = grid.missing.iter().filter(|&&m| m).count();
    has(
        &describe("missing-nan.nc", &holes),
        &[&format!("{missing} of 2592 cells missing")],
    );

    // More to choose than was said.
    let half = Selection {
        var: Some("field".to_owned()),
        ..Selection::default()
    };
    let said = describe("extra-dims.nc", &half);
    has(&said, &["To take one grid, also give: --at time=N"]);
    assert!(!said.contains("--var NAME"), "{said}");
}

/// NetCDF-4 things that the classic files made here cannot have.
#[test]
fn a_netcdf4_files_oddities_are_named() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/nc4-odds.nc");
    let file = Dataset::open(&path).unwrap();
    let said = file.describe(&Selection::default()).unwrap();
    has(
        &said,
        &[
            "It has groups too, whose variables are not read.",
            "kinds (lat 2, lon 4) cannot be drawn: a user-defined type",
            "names (lat 2) cannot be drawn: text",
            "cannot be drawn: a grid of more than 268435456 cells is too big",
        ],
    );
    let failure = file.read(&Selection::default()).unwrap_err();
    assert_eq!(failure.status(), 1);
    assert!(message(&failure).contains("too big"), "{failure}");
    assert!(!describe("base.nc", &Selection::default()).contains("groups"));
}

// ---------------------------------------------------------------------------
// Files made here.

const NORTH: &str = "degrees_north";
const EAST: &str = "degrees_east";

fn units(units: &str) -> Vec<(&'static str, Att)> {
    vec![("units", Att::Text(units.to_owned()))]
}

fn att(name: &'static str, value: &str) -> (&'static str, Att) {
    (name, Att::Text(value.to_owned()))
}

fn axis(name: &str, dim: usize, values: &[f64], attributes: Vec<(&'static str, Att)>) -> Var {
    Var::new(name, &[dim], Data::Double(values.to_vec())).with(attributes)
}

/// A variable counting up from 0 over dimensions of these lengths.
fn counting(name: &str, dims: &[usize], lengths: &[u32]) -> Var {
    let cells: u32 = dims.iter().map(|&d| lengths[d]).product();
    Var::new(
        name,
        dims,
        Data::Double((0..cells).map(f64::from).collect()),
    )
}

/// `(lat 2, lon 3)` with CF units, and whatever `more`.
fn plain(more: Vec<Var>) -> Vec<Var> {
    let mut vars = vec![
        axis("lat", 0, &[45.0, -45.0], units(NORTH)),
        axis("lon", 1, &[0.0, 120.0, 240.0], units(EAST)),
    ];
    vars.extend(more);
    vars
}

const PLAIN: [(&str, u32); 2] = [("lat", 2), ("lon", 3)];

fn made(dims: &[(&str, u32)], vars: &[Var]) -> Dataset {
    Dataset::from_bytes(cdf(dims, vars)).unwrap()
}

fn read(dims: &[(&str, u32)], vars: &[Var]) -> Result<Grid, Failure> {
    made(dims, vars).read(&Selection::default())
}

#[track_caller]
fn refused(dims: &[(&str, u32)], vars: &[Var], status: u8, want: &str) {
    let failure = read(dims, vars).expect_err(want);
    assert_eq!(failure.status(), status, "{failure}");
    assert!(message(&failure).contains(want), "{failure}");
}

#[test]
fn values_come_in_latitude_then_longitude_order() {
    let lengths = [2, 3, 2];
    // (lon, step, lat): value = 4 lon + 2 step + lat.
    let dims = [("lat", 2), ("lon", 3), ("step", 2)];
    let field = counting("v", &[1, 2, 0], &lengths);
    let file = made(&dims, &plain(vec![field]));
    let chosen = Selection {
        at: vec![("step".to_owned(), 1)],
        ..Selection::default()
    };
    let grid = file.read(&chosen).unwrap();
    assert_eq!(grid.values, [2.0, 6.0, 10.0, 3.0, 7.0, 11.0]);
}

#[test]
fn projected_grids_are_told_by_their_coordinates() {
    let grid = |y: Vec<(&'static str, Att)>, names: [&str; 2]| {
        vec![
            axis(names[0], 0, &[2000.0, 1000.0], y.clone()),
            axis(names[1], 1, &[0.0, 1000.0, 2000.0], y),
            counting("v", &[0, 1], &[2, 3]),
        ]
    };
    let dims = |names: [&'static str; 2]| [(names[0], 2), (names[1], 3)];
    let metres = "projected coordinates in metres";
    refused(&dims(["y", "x"]), &grid(units("m"), ["y", "x"]), 1, metres);
    for axis_attribute in ["Y", "X"] {
        let attributes = vec![att("units", "m"), att("axis", axis_attribute)];
        refused(&dims(["j", "i"]), &grid(attributes, ["j", "i"]), 1, metres);
    }
    refused(
        &dims(["y", "x"]),
        &grid(units("m"), ["y", "x"]),
        1,
        "cdo remapbil",
    );
    let km = grid(units("km"), ["y", "x"]);
    refused(&dims(["y", "x"]), &km, 1, "projected coordinates, not");
    let named = vec![att("standard_name", "projection_y_coordinate")];
    let failure = read(&dims(["j", "i"]), &grid(named, ["j", "i"])).unwrap_err();
    assert!(
        message(&failure).contains("projected coordinates, not"),
        "{failure}"
    );

    // Lengths that are not across the map are no projection.
    let depth = [("lat", 2), ("lon", 3), ("z", 2)];
    let level = axis(
        "z",
        2,
        &[0.0, 10.0],
        vec![att("units", "m"), att("axis", "Z")],
    );
    let said = read(
        &depth,
        &plain(vec![level, counting("v", &[2, 0, 1], &[2, 3, 2])]),
    );
    assert!(message(&said.unwrap_err()).contains("choose a z"));

    // Naming the axes overrules it, and then the numbers must be degrees.
    let file = made(&dims(["y", "x"]), &grid(units("m"), ["y", "x"]));
    for (lat_var, lon_var) in [(Some("y"), None), (None, Some("x"))] {
        let chosen = Selection {
            lat_var: lat_var.map(str::to_owned),
            lon_var: lon_var.map(str::to_owned),
            ..Selection::default()
        };
        let said = message(&file.read(&chosen).unwrap_err());
        assert!(!said.contains("projected"), "{said}");
    }
}

#[test]
fn rotated_poles_are_told_by_mapping_or_by_name() {
    let mapping = Var::new("rp", &[], Data::Char(vec![0]))
        .with(vec![att("grid_mapping_name", "rotated_latitude_longitude")]);
    for value in ["rp", "rp: lat lon"] {
        let field = counting("v", &[0, 1], &[2, 3]).with(vec![att("grid_mapping", value)]);
        refused(
            &PLAIN,
            &plain(vec![mapping.clone(), field]),
            1,
            "rotated pole",
        );
    }
    // A mapping of another kind changes nothing.
    let other = Var::new("crs", &[], Data::Char(vec![0]))
        .with(vec![att("grid_mapping_name", "latitude_longitude")]);
    let field = counting("v", &[0, 1], &[2, 3]).with(vec![att("grid_mapping", "crs")]);
    assert!(read(&PLAIN, &plain(vec![other, field])).is_ok());

    for name in ["grid_latitude", "grid_longitude"] {
        let vars = [
            axis("r", 0, &[1.0, -1.0], vec![att("standard_name", name)]),
            counting("v", &[0, 1], &[2, 3]),
        ];
        refused(&[("r", 2), ("s", 3)], &vars, 1, "rotated pole");
    }
}

#[test]
fn curved_grids_are_told_by_attributes_or_names() {
    let dims = [("j", 2), ("i", 3)];
    for names in [
        ["nav_lat", "nav_lon"],
        ["lat", "lon"],
        ["latitude", "longitude"],
    ] {
        let vars = [
            counting(names[0], &[0, 1], &[2, 3]),
            counting(names[1], &[0, 1], &[2, 3]),
            counting("v", &[0, 1], &[2, 3]),
        ];
        refused(&dims, &vars, 1, "curvilinear grid");
    }
    // Only one of the two is not enough.
    let vars = [
        counting("nav_lat", &[0, 1], &[2, 3]),
        counting("v", &[0, 1], &[2, 3]),
    ];
    refused(&dims, &vars, 1, "no coordinate variables");
    // Nor a pair on other dimensions.
    let vars = [
        counting("nav_lat", &[2, 1], &[2, 3, 2]),
        counting("nav_lon", &[2, 1], &[2, 3, 2]),
        counting("v", &[0, 1], &[2, 3, 2]),
    ];
    refused(
        &[("j", 2), ("i", 3), ("k", 2)],
        &vars,
        1,
        "no coordinate variables",
    );
}

#[test]
fn coordinates_may_have_other_names_than_their_dimensions() {
    let dims = [("j", 2), ("i", 3)];
    let vars = [
        axis("latitude_of_row", 0, &[45.0, -45.0], units(NORTH)),
        axis("longitude_of_column", 1, &[0.0, 120.0, 240.0], units(EAST)),
        counting("v", &[0, 1], &[2, 3]),
    ];
    let grid = read(&dims, &vars).unwrap();
    assert_eq!(
        (grid.lat.variable.as_str(), grid.lat.dimension.as_str()),
        ("latitude_of_row", "j")
    );

    // A dimension's own coordinate is taken before another on it, wherever it
    // comes in the file, and CF attributes before a name.
    let other = axis("lat_2", 0, &[40.0, -40.0], units(NORTH));
    let mut vars = vec![other];
    vars.extend(plain(vec![counting("v", &[0, 1], &[2, 3])]));
    assert_eq!(read(&PLAIN, &vars).unwrap().lat.variable, "lat");

    let by_name = axis("lat", 0, &[40.0, -40.0], Vec::new());
    let by_cf = axis("phi", 0, &[45.0, -45.0], units(NORTH));
    let vars = [
        by_name,
        by_cf,
        axis("lon", 1, &[0.0, 120.0, 240.0], units(EAST)),
        counting("v", &[0, 1], &[2, 3]),
    ];
    assert_eq!(read(&PLAIN, &vars).unwrap().lat.variable, "phi");
}

#[test]
fn two_claims_to_one_axis_on_different_dimensions_are_not_settled() {
    let dims = [("a", 2), ("b", 3)];
    let vars = [
        axis("a", 0, &[45.0, -45.0], units(NORTH)),
        axis("b", 1, &[45.0, 0.0, -45.0], units(NORTH)),
        counting("v", &[0, 1], &[2, 3]),
    ];
    refused(&dims, &vars, 2, "cannot tell which variables");
}

#[test]
fn rival_claims_to_an_axis_matter_only_if_nothing_settles_them() {
    let dims = [("a", 2), ("b", 3), ("lon", 3)];
    let lengths = [2, 3, 3];
    let lon = || axis("lon", 2, &[0.0, 120.0, 240.0], units(EAST));
    // With a longitude to go with either, and whether or not each is its
    // dimension's own coordinate.
    for names in [["a", "b"], ["p", "q"]] {
        let vars = [
            axis(names[0], 0, &[45.0, -45.0], units(NORTH)),
            axis(names[1], 1, &[45.0, 0.0, -45.0], units(NORTH)),
            lon(),
            counting("v", &[0, 1, 2], &lengths),
        ];
        refused(&dims, &vars, 2, "cannot tell which variables");
    }

    // A stronger claim settles it.
    let vars = [
        axis("a", 0, &[45.0, -45.0], units(NORTH)),
        axis("y", 1, &[45.0, 0.0, -45.0], Vec::new()),
        lon(),
        counting("v", &[0, 1, 2], &lengths),
    ];
    let failure = read(&[("a", 2), ("y", 3), ("lon", 3)], &vars).unwrap_err();
    assert!(message(&failure).contains("choose a y"), "{failure}");

    // Two claims on one dimension are no puzzle: either places it.
    let vars = [
        axis("p", 0, &[45.0, -45.0], units(NORTH)),
        axis("q", 0, &[45.0, -45.0], units(NORTH)),
        axis("lon", 1, &[0.0, 120.0, 240.0], units(EAST)),
        counting("v", &[0, 1], &[2, 3]),
    ];
    let grid = read(&[("j", 2), ("lon", 3)], &vars).unwrap();
    assert_eq!(grid.lat.variable, "p");
}

#[test]
fn a_series_along_a_coordinate_is_not_mesh_data() {
    let vars = [
        counting("depth", &[0], &[2]),
        counting("profile", &[0], &[2]),
    ];
    let file = made(&[("depth", 2)], &vars);
    let said = file.describe(&Selection::default()).unwrap();
    has(
        &said,
        &["profile (depth 2) cannot be drawn: only one dimension"],
    );
    assert!(!said.contains("mesh"), "{said}");
}

#[test]
fn a_row_of_values_beside_a_grid_is_not_mesh_data() {
    let vars = plain(vec![
        counting("v", &[0, 1], &[2, 3]),
        counting("modes", &[2], &[2, 3, 4]),
    ]);
    let file = made(&[("lat", 2), ("lon", 3), ("fourier", 4)], &vars);
    let said = file.describe(&Selection::default()).unwrap();
    has(
        &said,
        &["modes (fourier 4) cannot be drawn: only one dimension"],
    );
    assert!(!said.contains("mesh"), "{said}");
}

#[test]
fn a_row_of_values_in_a_file_with_no_grid_is_taken_for_mesh_data() {
    let file = made(&[("cell", 4)], &[counting("v", &[0], &[4])]);
    let said = file.describe(&Selection::default()).unwrap();
    has(
        &said,
        &["v (cell 4) cannot be drawn: only one dimension, as in a per-region mesh"],
    );
}

#[test]
fn units_that_are_no_angle_rule_out_a_name() {
    let mut vars = plain(vec![counting("v", &[0, 1], &[2, 3])]);
    vars[0] = axis("lat", 0, &[45.0, -45.0], units("hPa"));
    refused(&PLAIN, &vars, 2, "cannot tell which variables");
}

#[test]
fn two_grids_may_share_one_axis() {
    let dims = [("lat", 2), ("lon", 3), ("lon_b", 3)];
    let lengths = [2, 3, 3];
    let vars = plain(vec![
        axis("lon_b", 2, &[10.0, 130.0, 250.0], units(EAST)),
        counting("a", &[0, 1], &lengths),
        counting("b", &[0, 2], &lengths),
    ]);
    let said = made(&dims, &vars).describe(&Selection::default()).unwrap();
    has(&said, &["Axes of a:", "Axes of b:"]);
}

#[test]
fn an_unknown_coordinate_is_not_guessed_at() {
    let dims = [("lat", 2), ("xc", 3)];
    let lat = axis("lat", 0, &[45.0, -45.0], units(NORTH));
    let other = axis("xc", 1, &[0.0, 120.0, 240.0], Vec::new());
    let vars = [lat.clone(), other, counting("v", &[0, 1], &[2, 3])];
    refused(&dims, &vars, 2, "cannot tell which variables");
    // With nothing to name, it is not a question of naming.
    let vars = [lat, counting("v", &[0, 1], &[2, 3])];
    refused(&dims, &vars, 1, "no coordinate variables");
}

#[test]
fn x_and_y_that_number_the_cells_are_not_degrees() {
    let dims = [("y", 3), ("x", 4)];
    let grid = |y: Data, x: Data, attributes: Vec<(&'static str, Att)>| {
        vec![
            Var::new("y", &[0], y).with(attributes.clone()),
            Var::new("x", &[1], x).with(attributes),
            counting("v", &[0, 1], &[3, 4]),
        ]
    };
    for first in [0, 1] {
        let count = |n| Data::Int((first..first + n).collect());
        let vars = grid(count(3), count(4), Vec::new());
        refused(&dims, &vars, 2, "cannot tell which variables");
    }
    let degrees = grid(
        Data::Int(vec![60, 0, -60]),
        Data::Int(vec![0, 90, 180, 270]),
        Vec::new(),
    );
    assert!(read(&dims, &degrees).is_ok());
    let count = |n| (0..n).map(f64::from).collect::<Vec<_>>();
    // Stored as fractions, or said to be degrees, they are taken as that.
    let floats = grid(Data::Double(count(3)), Data::Double(count(4)), Vec::new());
    assert!(read(&dims, &floats).is_ok());
    let stated = grid(
        Data::Int(vec![0, 1, 2]),
        Data::Int(vec![0, 1, 2, 3]),
        units("degrees"),
    );
    assert!(read(&dims, &stated).is_ok());
}

#[test]
fn numbers_that_cannot_be_an_axis_are_refused_by_name() {
    let with_lat = |values: &[f64]| {
        let mut vars = plain(vec![counting("v", &[0, 1], &[2, 3])]);
        vars[0] = axis("lat", 0, values, units(NORTH));
        vars
    };
    refused(
        &PLAIN,
        &with_lat(&[10.0, 10.0]),
        1,
        "coordinate lat does not run",
    );
    refused(
        &PLAIN,
        &with_lat(&[100.0, 0.0]),
        1,
        "coordinate lat goes outside",
    );
    refused(
        &PLAIN,
        &with_lat(&[f64::NAN, 0.0]),
        1,
        "coordinate lat has missing",
    );
    let mut vars = with_lat(&[45.0, -45.0]);
    vars[1] = axis("lon", 1, &[0.0, 100.0, 50.0], units(EAST));
    refused(&PLAIN, &vars, 1, "coordinate lon does not run");
}

#[test]
fn packed_coordinates_are_unpacked() {
    let mut attributes = units(NORTH);
    attributes.push(("scale_factor", Att::Double(vec![0.5])));
    attributes.push(("add_offset", Att::Double(vec![5.0])));
    let mut vars = plain(vec![counting("v", &[0, 1], &[2, 3])]);
    vars[0] = Var::new("lat", &[0], Data::Short(vec![80, -100])).with(attributes);
    let grid = read(&PLAIN, &vars).unwrap();
    assert_eq!(grid.lat.values, [45.0, -45.0]);
}

#[test]
fn an_empty_dimension_leaves_nothing_to_draw() {
    let dims = [("lat", 2), ("lon", 3), ("time", 0)];
    let field = Var::new("v", &[2, 0, 1], Data::Double(Vec::new()));
    refused(
        &dims,
        &plain(vec![field]),
        1,
        "dimension time has no values",
    );
}

#[test]
fn each_thing_that_is_no_grid_is_listed_for_what_it_is() {
    let dims = [("lat", 2), ("lon", 3), ("n", 2), ("cell", 2), ("t", 2)];
    let lengths = [2, 3, 2, 2, 2];
    let vars = plain(vec![
        axis("t", 4, &[0.0, 1.0], Vec::new()),
        counting("series", &[4], &lengths),
        counting("by_region", &[3], &lengths),
        counting("also_by_region", &[3], &lengths),
        counting("table", &[4, 2], &lengths),
        counting("beside_table", &[2], &lengths),
        counting("edges", &[0, 2], &lengths),
        counting("zonal", &[0, 4], &lengths),
        counting("v", &[0, 1], &lengths),
    ]);
    let said = made(&dims, &vars).describe(&Selection::default()).unwrap();
    has(
        &said,
        &[
            "series (t 2) cannot be drawn: only one dimension",
            "by_region (cell 2) cannot be drawn: only one dimension",
            "also_by_region (cell 2) cannot be drawn: only one dimension",
            "table (t 2, n 2) cannot be drawn: not on the latitude",
            "beside_table (n 2) cannot be drawn: only one dimension",
            "edges (lat 2, n 2) cannot be drawn: not on the latitude",
            "zonal (lat 2, t 2) cannot be drawn: not on the latitude",
            "v (lat 2, lon 3) can be drawn",
        ],
    );
}

#[test]
fn bounds_and_grid_mappings_are_not_data() {
    let dims = [("lat", 2), ("lon", 3), ("nv", 2)];
    let mut vars = plain(vec![counting("v", &[0, 1], &[2, 3, 2])]);
    vars[0] = axis("lat", 0, &[45.0, -45.0], {
        let mut a = units(NORTH);
        a.push(att("bounds", "edge"));
        a
    });
    // On both axes, so it would be drawable.
    vars.push(counting("edge", &[0, 1], &[2, 3, 2]));
    vars.push(
        counting("crs", &[0, 1], &[2, 3, 2])
            .with(vec![att("grid_mapping_name", "latitude_longitude")]),
    );
    let said = made(&dims, &vars).describe(&Selection::default()).unwrap();
    has(
        &said,
        &[
            "edge (lat 2, lon 3) coordinate",
            "crs (lat 2, lon 3) coordinate",
        ],
    );
    assert_eq!(read(&dims, &vars).unwrap().name, "v");
}

#[test]
fn the_reason_given_for_a_file_is_the_most_telling() {
    let dims = [("cell", 2), ("j", 2), ("i", 3)];
    let lengths = [2, 2, 3];
    let vars = [
        counting("by_region", &[0], &lengths),
        counting("nav_lat", &[1, 2], &lengths),
        counting("nav_lon", &[1, 2], &lengths),
        counting("v", &[1, 2], &lengths),
    ];
    refused(&dims, &vars, 1, "curvilinear grid");

    // Mesh data tell more than a table without coordinates, too.
    let vars = [
        counting("by_region", &[0], &lengths),
        counting("table", &[1, 2], &lengths),
    ];
    refused(&dims, &vars, 1, "per-region mesh with no coordinates");
    let advice = "Convert it to a latitude-longitude grid first.";
    refused(&dims, &vars, 1, advice);
}

#[test]
fn naming_the_axes_is_offered_where_there_are_coordinates_to_name() {
    let dims = [("a", 2), ("b", 3)];
    let field = counting("v", &[0, 1], &[2, 3]);
    // Not called after their dimensions, so they may be anything.
    let vars = [
        counting("size_of_a", &[0], &[2, 3]),
        counting("size_of_b", &[1], &[2, 3]),
        field.clone(),
    ];
    let failure = read(&dims, &vars).unwrap_err();
    assert_eq!(failure.status(), 1);
    assert!(
        message(&failure).contains("name them with --lat-var"),
        "{failure}"
    );
    let vars = [
        counting("a", &[0], &[2, 3]),
        counting("b", &[1], &[2, 3]),
        field,
    ];
    refused(&dims, &vars, 2, "cannot tell which variables");
}

#[test]
fn what_is_named_must_be_there() {
    let file = made(&PLAIN, &plain(vec![counting("v", &[0, 1], &[2, 3])]));
    for name in ["nope", "v"] {
        for (option, selection) in [
            (
                "--lat-var",
                Selection {
                    lat_var: Some(name.to_owned()),
                    ..Selection::default()
                },
            ),
            (
                "--lon-var",
                Selection {
                    lon_var: Some(name.to_owned()),
                    ..Selection::default()
                },
            ),
        ] {
            let failure = file.read(&selection).unwrap_err();
            assert_eq!(failure.status(), 2);
            let want = format!("{option} {name}: there is no one-dimensional");
            assert!(message(&failure).contains(&want), "{failure}");
        }
    }
}

#[test]
fn a_choice_that_does_not_fit_is_a_mistake() {
    let dims = [("lat", 2), ("lon", 3), ("t", 4), ("one", 1), ("z", 2)];
    let lengths = [2, 3, 4, 1, 2];
    let vars = plain(vec![
        counting("u", &[2, 3, 0, 1], &lengths),
        counting("w", &[4, 0, 1], &lengths),
        counting("series", &[2], &lengths),
    ]);
    let file = made(&dims, &vars);
    let choose = |var: Option<&str>, at: &[(&str, u64)]| Selection {
        var: var.map(str::to_owned),
        at: at.iter().map(|&(n, i)| (n.to_owned(), i)).collect(),
        ..Selection::default()
    };
    let check = |selection: Selection, want: &str| {
        let failure = file.read(&selection).unwrap_err();
        assert_eq!(failure.status(), 2, "{failure}");
        assert!(message(&failure).contains(want), "{selection:?}: {failure}");
    };
    check(
        choose(None, &[]),
        "several variables can be drawn: choose a variable, a t and a z   --var NAME, one of u, w",
    );
    check(choose(None, &[("t", 0), ("z", 0)]), "choose a variable");
    check(
        choose(Some("u"), &[]),
        "choose a t   --at t=N, N from 0 to 3",
    );
    // With one variable to take, it is not said that there are several.
    let failure = file.read(&choose(Some("u"), &[])).unwrap_err();
    assert!(failure.to_string().starts_with("choose a t"), "{failure}");
    check(
        choose(Some("nope"), &[]),
        "--var nope: there is no variable of that name; can be drawn: u, w",
    );
    check(choose(Some("lat"), &[]), "--var lat: it is a coordinate");
    check(
        choose(Some("series"), &[]),
        "--var series: only one dimension",
    );
    check(choose(Some("u"), &[("z", 0)]), "u has no extra dimension z");
    check(
        choose(Some("u"), &[("t", 4)]),
        "t has 4 values, numbered 0 to 3",
    );
    check(
        choose(Some("u"), &[("t", 0), ("one", 1)]),
        "one has 1 values, numbered 0 to 0",
    );
    check(
        choose(Some("u"), &[("t", 0), ("t", 0)]),
        "--at gives t twice",
    );

    // Indices count from 0, and a dimension of one value may be named or not.
    let first = |selection| file.read(&selection).unwrap().values[0];
    assert!((first(choose(Some("u"), &[("t", 3)])) - 18.0).abs() < 1e-12);
    assert!((first(choose(Some("u"), &[("t", 0), ("one", 0)]))).abs() < 1e-12);
    assert!((first(choose(Some("w"), &[("z", 1)])) - 6.0).abs() < 1e-12);
}

#[test]
fn nothing_to_draw_with_a_choice_given_is_still_said() {
    let dims = [("t", 2)];
    let vars = [counting("series", &[0], &[2])];
    let file = made(&dims, &vars);
    let chosen = Selection {
        var: Some("series".to_owned()),
        ..Selection::default()
    };
    let failure = file.describe(&chosen).unwrap_err();
    assert_eq!(failure.status(), 2);
    assert!(
        message(&failure).ends_with("per-region mesh with no coordinates"),
        "{failure}"
    );
    let at = Selection {
        at: vec![("t".to_owned(), 0)],
        ..Selection::default()
    };
    assert_eq!(file.describe(&at).unwrap_err().status(), 1);
}

#[test]
fn extra_dimensions_are_described_with_what_is_known() {
    let dims = [("lat", 2), ("lon", 3), ("bare", 2), ("one", 1), ("gap", 2)];
    let lengths = [2, 3, 2, 1, 2];
    let mut gap = axis("gap", 4, &[f64::NAN, 7.0], Vec::new());
    gap.attributes.clear();
    let vars = plain(vec![
        axis("one", 3, &[5.0], units("s")),
        gap,
        counting("v", &[2, 3, 4, 0, 1], &lengths),
    ]);
    let said = made(&dims, &vars).describe(&Selection::default()).unwrap();
    has(
        &said,
        &[
            "bare, 2 values; --at bare=0 to bare=1",
            "one, 1 value: 5 (s); chosen without asking",
            "gap, 2 values: missing to 7; --at gap=0",
        ],
    );
}

#[test]
fn uneven_axes_and_two_pairs_of_them_are_described() {
    let dims = [("lat", 3), ("lon", 3), ("lat_b", 2), ("lon_b", 3)];
    let lengths = [3, 3, 2, 3];
    let vars = [
        axis("lat", 0, &[80.0, 70.0, -75.0], units(NORTH)),
        axis("lon", 1, &[0.0, 10.0, 40.0], units(EAST)),
        axis("lat_b", 2, &[45.0, -45.0], units(NORTH)),
        axis("lon_b", 3, &[0.0, 120.0, 240.0], units(EAST)),
        counting("a", &[0, 1], &lengths),
        counting("b", &[2, 3], &lengths),
        counting("c", &[0, 1], &lengths),
    ];
    let said = made(&dims, &vars).describe(&Selection::default()).unwrap();
    has(
        &said,
        &[
            "Axes of a, c: latitude: lat,",
            "80 to -75, unevenly spaced",
            "Axes of b: latitude: lat_b,",
        ],
    );
}

#[test]
fn a_record_variable_cut_short_is_refused() {
    let dims = [("lat", 2), ("lon", 3), ("t", 0)];
    let field = Var::new("v", &[2, 0, 1], Data::Double(vec![0.0; 12]));
    let whole = cdf(&dims, &plain(vec![field]));
    assert!(Dataset::from_bytes(whole.clone()).is_ok());
    let failure = Dataset::from_bytes(whole[..whole.len() - 1].to_vec())
        .err()
        .unwrap();
    assert!(message(&failure).contains("damaged"), "{failure}");
}

#[test]
fn a_file_is_refused_if_one_byte_of_a_variable_is_gone() {
    let whole = cdf(&PLAIN, &plain(vec![counting("v", &[0, 1], &[2, 3])]));
    assert!(Dataset::from_bytes(whole.clone()).is_ok());
    let failure = Dataset::from_bytes(whole[..whole.len() - 1].to_vec())
        .err()
        .unwrap();
    assert!(
        message(&failure).contains("v is said to reach"),
        "{failure}"
    );
}
