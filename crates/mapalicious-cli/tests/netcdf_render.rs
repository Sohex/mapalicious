//! `mapalicious render` on NetCDF grids.
//!
//! What a map should show is worked out here from the formulas the samples were
//! made with and from the colour maps' published values, not from the code that
//! draws them.

#![cfg(feature = "netcdf")]
// A failed `assert_eq!` would print every byte of two pictures.
#![allow(clippy::manual_assert_eq, reason = "whole pictures")]

use std::fs;

use assert_cmd::Command;
use image::RgbImage;
use mapalicious::{Projection, TetraRect, lonlat_from_vector};
use serde_json::Value;

#[allow(dead_code, reason = "netcdf.rs uses the rest")]
mod cdf;
mod dir;
use cdf::{Att, Data, Var, cdf};
use dir::{Dir, fixture};

const BACKGROUND: [u8; 3] = [13, 16, 21];
/// Width of the maps compared, and then 346 high.
const WIDTH: u32 = 600;

fn sample(name: &str) -> String {
    fixture(&format!("netcdf/{name}"))
}

fn manifest() -> serde_json::Map<String, Value> {
    let text = fs::read_to_string(sample("manifest.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&text).unwrap();
    manifest["files"].as_object_mut().unwrap().clone()
}

/// The manifest's options as they are typed.
fn options(entry: &Value) -> Vec<String> {
    let options = &entry["options"];
    let mut typed = Vec::new();
    for (key, flag) in [
        ("var", "--var"),
        ("lat_var", "--lat-var"),
        ("lon_var", "--lon-var"),
    ] {
        if let Some(name) = options[key].as_str() {
            typed.extend([flag.to_owned(), name.to_owned()]);
        }
    }
    for (dimension, index) in options["at"].as_object().into_iter().flatten() {
        typed.extend(["--at".to_owned(), format!("{dimension}={index}")]);
    }
    typed
}

/// Draws `input` small, with more arguments: the map and what was said.
#[track_caller]
fn draw<S: AsRef<str>>(dir: &Dir, input: &str, more: &[S]) -> (RgbImage, String) {
    let width = WIDTH.to_string();
    let mut args = vec!["render", input, "--width", &width, "-o", "map.png"];
    args.extend(more.iter().map(AsRef::as_ref));
    let said = dir.succeed(&args);
    let map = dir.picture("map.png");
    fs::remove_file(dir.path("map.png")).unwrap();
    (map, said)
}

#[test]
fn every_sample_draws_or_says_why_not() {
    let dir = Dir::new("every-sample");
    for (name, entry) in &manifest() {
        let input = sample(name);
        let plain = ["render", &input, "--width", "100", "-o", "map.png"];
        let reason = match (name.as_str(), entry["reason"].as_str()) {
            // Nothing in these says they were meant to be NetCDF.
            ("invalid-empty.nc", _) => "the file is empty",
            ("invalid-magic.nc", _) => "not a PNG, JPEG or NetCDF file",
            // Which of two land variables is land is not asked here, only
            // which to draw.
            (_, Some("two land variables")) => "several variables can be drawn",
            (_, reason) => reason.unwrap_or_default(),
        };
        match entry["outcome"].as_str().unwrap() {
            "draws" => {
                let said = dir.succeed(&plain);
                assert!(said.contains("wrote map.png (100 x 58)"), "{name}: {said}");
                fs::remove_file(dir.path("map.png")).unwrap();
            }
            "needs-choice" => {
                // The message may be of one of several things to choose.
                let (status, said) = dir.run(&plain);
                assert_eq!(status, 2, "{name}: {said}");
                let said = said.replace('\n', " ");
                assert!(said.contains(reason), "{name}: {said}");
                for candidate in entry["candidates"].as_array().into_iter().flatten() {
                    assert!(said.contains(candidate.as_str().unwrap()), "{name}: {said}");
                }
                assert!(dir.files().is_empty(), "{name}");
                let chosen = options(entry);
                let mut args = plain.to_vec();
                args.extend(chosen.iter().map(String::as_str));
                dir.succeed(&args);
                fs::remove_file(dir.path("map.png")).unwrap();
            }
            "unsupported" | "invalid" => dir.refuse(&plain, 1, &[reason, name]),
            other => panic!("{name}: outcome {other}"),
        }
        assert!(dir.files().is_empty(), "{name}: {:?}", dir.files());
    }
}

/// The furthest apart any channel of two maps is, and the mean over all.
fn apart(a: &RgbImage, b: &RgbImage) -> (u8, f64) {
    assert_eq!(a.dimensions(), b.dimensions());
    let differences: Vec<u8> = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(a, b)| a.abs_diff(*b))
        .collect();
    let most = differences.iter().copied().max().unwrap();
    let sum: u64 = differences.iter().map(|&d| u64::from(d)).sum();
    #[allow(clippy::cast_precision_loss, reason = "a small picture")]
    let mean = sum as f64 / differences.len() as f64;
    (most, mean)
}

/// The same field in every layout of the manifest, over the same range.
///
/// Files with the reference's cells and its numbers give the same picture. One
/// stored to the nearest `step` is off by at most half of that in value, and
/// viridis changes by at most 8 levels for 1 in 100. Where the cells themselves
/// differ, each file is interpolated between its own: straight lines 5 degrees
/// apart stray from this field by at most 0.11, but beyond the last row, held
/// towards the pole, by up to 1.4, which is 11 levels.
#[test]
fn the_same_field_in_every_layout_draws_the_same_map() {
    let dir = Dir::new("layouts");
    let flags = ["--no-graticule", "--range", "0,100"];
    let (base, _) = draw(&dir, &sample("base.nc"), &flags);
    let mut kinds = [0; 3];
    for (name, entry) in &manifest() {
        let outcome = entry["outcome"].as_str().unwrap();
        if entry["quantity"] != "field" || outcome == "unsupported" {
            continue;
        }
        // These are compared below, and these have not all the cells.
        if name.starts_with("missing-") || name == "unsigned-byte.nc" {
            continue;
        }
        if entry["coverage"] == "regional" {
            continue;
        }
        let mut args = options(entry);
        // Slice `t, k` of extra dimensions has this added to it.
        let at = |dimension: &str| entry["options"]["at"][dimension].as_f64().unwrap_or(0.0);
        let added = 1000.0 * at("time") + 100.0 * at("level");
        args.extend([
            "--no-graticule".to_owned(),
            format!("--range={added},{}", added + 100.0),
        ]);
        let (map, _) = draw(&dir, &sample(name), &args);
        let (most, mean) = apart(&map, &base);
        let other_cells = ["lat-gaussian.nc", "lat-poles.nc", "lon-cyclic.nc"];
        let step = entry["step"].as_f64();
        let (kind, allowed) = if other_cells.contains(&name.as_str()) {
            assert!(mean < 1.0, "{name}: {mean}");
            (2, 11)
        } else if let Some(step) = step {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few levels"
            )]
            let levels = (step / 2.0 * 8.0).ceil() as u8;
            (1, levels)
        // Kept in single precision, but offset, so not the same numbers.
        } else if added > 0.0 {
            (1, 1)
        } else {
            // Single and double precision may round a level apart.
            let double =
                entry["format"] == "NETCDF3_64BIT_OFFSET" || name == "format-netcdf4-deflate.nc";
            (0, u8::from(double))
        };
        assert!(most <= allowed, "{name}: {most}, mean {mean}");
        kinds[kind] += 1;
    }
    assert!(
        kinds[0] >= 15 && kinds[1] >= 6 && kinds[2] == 3,
        "{kinds:?}"
    );

    // Regional ones agree wherever their own cells have the neighbours.
    for name in ["regional.nc", "regional-dateline.nc"] {
        let (map, _) = draw(&dir, &sample(name), &flags);
        let mut compared = 0;
        for (col, row, lon, lat) in places() {
            let (lat_reach, west, east) = if name == "regional.nc" {
                // Its outer centres are at 57.5 and -27.5, -37.5 and 77.5.
                ((-27.5, 57.5), -37.5, 77.5)
            } else {
                ((-27.5, 27.5), 122.5, -122.5)
            };
            let across = if west < east {
                (west..=east).contains(&lon)
            } else {
                lon >= west || lon <= east
            };
            if across && (lat_reach.0..=lat_reach.1).contains(&lat) {
                // Counted from another column, so a level may round apart.
                for (got, want) in map[(col, row)].0.iter().zip(base[(col, row)].0) {
                    assert!(got.abs_diff(want) <= 1, "{name} {lon} {lat}");
                }
                compared += 1;
            }
        }
        assert!(compared > 5000, "{name}: {compared}");
    }
}

#[test]
fn every_way_of_marking_missing_data_draws_the_same_map() {
    let dir = Dir::new("missing");
    let flags = ["--no-graticule", "--range", "0,100"];
    let (first, _) = draw(&dir, &sample("missing-nan.nc"), &flags);
    for (name, allowed) in [
        ("missing-nan-fillvalue.nc", 0),
        ("missing-missingvalue.nc", 0),
        ("missing-fillvalue.nc", 1),
        ("missing-both.nc", 1),
        // Stored to the nearest half.
        ("unsigned-byte.nc", 2),
    ] {
        let (map, said) = draw(&dir, &sample(name), &flags);
        assert!(said.contains("of 2592 cells are missing"), "{name}: {said}");
        let (most, _) = apart(&map, &first);
        assert!(most <= allowed, "{name}: {most}");
    }
}

/// Each pixel of a map in the rest position, and where on the globe its middle
/// is.
fn places() -> Vec<(u32, u32, f64, f64)> {
    let projection = TetraRect::new();
    let extent = projection.extent();
    let height = 346;
    let mut places = Vec::new();
    for row in 0..height {
        for col in 0..WIDTH {
            let x = extent.x_min
                + (f64::from(col) + 0.5) / f64::from(WIDTH) * (extent.x_max - extent.x_min);
            let y = extent.y_max
                - (f64::from(row) + 0.5) / f64::from(height) * (extent.y_max - extent.y_min);
            let (lon, lat) = lonlat_from_vector(projection.inverse(x, y).unwrap());
            places.push((col, row, lon, lat));
        }
    }
    places
}

/// The samples' field, from the formula in `fixtures/README.md`.
fn field(lat: f64, lon: f64) -> f64 {
    let (a, o) = (lat.to_radians(), lon.to_radians());
    50.0 + 30.0 * a.sin()
        + 16.0 * a.cos() * o.sin()
        + 8.0 * a.cos() * o.cos()
        + 6.0 * (2.0 * a).sin() * (2.0 * o).cos()
}

/// `ColorBrewer`'s `RdBu`, as published, from its blue end.
const RDBU: [[f64; 3]; 11] = [
    [5.0, 48.0, 97.0],
    [33.0, 102.0, 172.0],
    [67.0, 147.0, 195.0],
    [146.0, 197.0, 222.0],
    [209.0, 229.0, 240.0],
    [247.0, 247.0, 247.0],
    [253.0, 219.0, 199.0],
    [244.0, 165.0, 130.0],
    [214.0, 96.0, 77.0],
    [178.0, 24.0, 43.0],
    [103.0, 0.0, 31.0],
];

/// The diverging map's colour a fraction `t` of the way along.
fn blue_red(t: f64) -> [f64; 3] {
    let place = t.clamp(0.0, 1.0) * 10.0;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0 to 9"
    )]
    let under = (place.floor() as usize).min(9);
    #[allow(clippy::cast_precision_loss, reason = "0 to 9")]
    let part = place - under as f64;
    std::array::from_fn(|k| RDBU[under][k] * (1.0 - part) + RDBU[under + 1][k] * part)
}

#[track_caller]
fn close(got: image::Rgb<u8>, want: [f64; 3], within: f64, what: &str) {
    for (got, want) in got.0.iter().zip(want) {
        assert!(
            (f64::from(*got) - want).abs() <= within,
            "{what}: {got}, not {want}"
        );
    }
}

/// Every pixel against the field's formula. The grid is interpolated within 0.11
/// of it, which is under a level on this map, and rounding adds half.
#[test]
fn a_quantity_shows_the_colours_of_its_values() {
    let dir = Dir::new("continuous");
    let flags = [
        "--no-graticule",
        "--supersample=1",
        "--colormap=blue-red",
        "--range=0,100",
    ];
    let (map, _) = draw(&dir, &sample("base.nc"), &flags);
    let mut compared = 0;
    for (col, row, lon, lat) in places() {
        // Beyond the last rows' centres the row is held.
        if lat.abs() > 87.5 {
            continue;
        }
        let want = blue_red(field(lat, lon) / 100.0);
        close(map[(col, row)], want, 2.0, &format!("{lon} {lat}"));
        compared += 1;
    }
    assert!(compared > 200_000, "{compared}");
}

/// Whether the cell whose centre is nearest has no data.
fn in_hole(lat: f64, lon: f64) -> bool {
    let (a, o) = (centre(lat).to_radians(), centre(lon).to_radians());
    let (b, p) = (20.0_f64.to_radians(), (-60.0_f64).to_radians());
    let cosine = a.sin() * b.sin() + a.cos() * b.cos() * (o - p).cos();
    cosine.clamp(-1.0, 1.0).acos().to_degrees() < 25.0
}

/// The centre of the 5 degree cell a latitude or longitude is in.
fn centre(degrees: f64) -> f64 {
    ((degrees / 5.0).floor() + 0.5) * 5.0
}

/// Whether a place is so near the side of a 5 degree cell that the picture the
/// map is drawn through, 0.3 degrees to a pixel, may put it over.
fn by_a_side(lat: f64, lon: f64) -> bool {
    [lat, lon]
        .iter()
        .any(|v| (v - centre(*v)).abs() > 2.5 - 0.3)
}

#[test]
fn missing_cells_show_the_background_and_take_nothing_from_the_rest() {
    let dir = Dir::new("holes");
    let flags = [
        "--no-graticule",
        "--supersample=1",
        "--colormap=blue-red",
        "--range=0,100",
    ];
    let (map, _) = draw(&dir, &sample("missing-nan.nc"), &flags);
    let mut holes = 0;
    for (col, row, lon, lat) in places() {
        if lat.abs() > 87.5 || by_a_side(lat, lon) {
            continue;
        }
        let what = format!("{lon} {lat}");
        if in_hole(lat, lon) {
            assert_eq!(map[(col, row)].0, BACKGROUND, "{what}");
            holes += 1;
        } else {
            // Beside the hole fewer cells are blended, so the value is that of
            // somewhere within half a cell: off by no more than 1.6.
            let near = [-5.0, 0.0, 5.0].iter().any(|dy| {
                [-5.0, 0.0, 5.0]
                    .iter()
                    .any(|dx| in_hole(lat + dy, lon + dx))
            });
            let within = if near { 26.0 } else { 2.0 };
            close(
                map[(col, row)],
                blue_red(field(lat, lon) / 100.0),
                within,
                &what,
            );
        }
    }
    assert!(holes > 2000, "{holes}");
}

/// The samples' classes: 0 ocean, 1 land and 2 inland water.
fn surface_class(lat: f64, lon: f64) -> usize {
    let (a, o) = (lat.to_radians(), lon.to_radians());
    let metres = (1000.0
        * (0.5 * a.sin() - 0.15
            + a.cos() * (o.sin() + 0.6 * (2.0 * o + std::f64::consts::FRAC_PI_3).cos())))
    .round_ties_even();
    let (b, p) = (30.0_f64.to_radians(), 90.0_f64.to_radians());
    let cosine = a.sin() * b.sin() + a.cos() * b.cos() * (o - p).cos();
    let inland = cosine.clamp(-1.0, 1.0).acos().to_degrees() < 12.0;
    match (metres > 0.0, inland) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    }
}

/// Each pixel is the colour of the cell it is in, from Okabe and Ito's palette:
/// no blend of classes, and no colour of a class between two.
#[test]
fn a_category_shows_the_colour_of_its_cell() {
    let dir = Dir::new("categorical");
    let flags = ["--no-graticule", "--supersample=1"];
    let (map, said) = draw(&dir, &sample("land-classes.nc"), &flags);
    assert!(said.contains("it has flag_values"), "{said}");
    assert!(
        said.contains("0 (ocean) blue, 1 (land) orange, 2 (inland_water) bluish green"),
        "{said}"
    );
    let palette = [[0, 114, 178], [230, 159, 0], [0, 158, 115]];
    let mut seen = [0; 3];
    for (col, row, lon, lat) in places() {
        if by_a_side(lat, lon) {
            continue;
        }
        let class = surface_class(centre(lat), centre(lon));
        assert_eq!(map[(col, row)].0, palette[class], "{lon} {lat}");
        seen[class] += 1;
    }
    assert!(seen.iter().all(|&n| n > 500), "{seen:?}");

    // Told that they are quantities, it blends them.
    let (blended, said) = draw(
        &dir,
        &sample("land-classes.nc"),
        &["--values", "continuous"],
    );
    assert!(said.contains("drawn as continuous"), "{said}");
    let colours: std::collections::HashSet<_> = blended.pixels().map(|p| p.0).collect();
    assert!(colours.len() > 100, "{}", colours.len());
}

/// A regional grid's cells reach half way to where their neighbours would be.
#[test]
fn a_regional_grid_covers_its_cells_and_no_more() {
    let dir = Dir::new("regional");
    for (name, south, north, west, east) in [
        ("regional.nc", -30.0, 60.0, -40.0, 80.0),
        ("regional-dateline.nc", -30.0, 30.0, 120.0, -120.0),
    ] {
        let (map, said) = draw(&dir, &sample(name), &["--no-graticule", "--supersample=1"]);
        assert!(said.contains("warning: the grid does not cover"), "{said}");
        for (col, row, lon, lat) in places() {
            let across = |west: f64, east: f64| {
                if west < east {
                    (west..=east).contains(&lon)
                } else {
                    lon >= west || lon <= east
                }
            };
            let inside =
                (south + 0.3..=north - 0.3).contains(&lat) && across(west + 0.3, east - 0.3);
            let outside =
                !((south - 0.3..=north + 0.3).contains(&lat) && across(west - 0.3, east + 0.3));
            let background = map[(col, row)].0 == BACKGROUND;
            if inside {
                assert!(!background, "{name} {lon} {lat}");
            } else if outside {
                assert!(background, "{name} {lon} {lat}");
            }
        }
    }
    let (_, said) = draw(&dir, &sample("base.nc"), &["--no-graticule"]);
    assert!(!said.contains("warning"), "{said}");
    assert!(!said.contains("missing"), "{said}");

    // Either way short of the globe is enough to warn of.
    dir.write("band.nc", grid(&[10.0, -10.0], &[0.0, 90.0, 180.0, 270.0]));
    dir.write("wedge.nc", grid(&[45.0, -45.0], &[0.0, 10.0]));
    for input in ["band.nc", "wedge.nc"] {
        let (_, said) = draw(&dir, input, &["--no-graticule"]);
        assert!(said.contains("does not cover"), "{input}: {said}");
    }
}

/// A file of one variable counting over these latitudes and longitudes.
fn grid(lat: &[f64], lon: &[f64]) -> Vec<u8> {
    let degrees = |units: &str| vec![("units", Att::Text(units.to_owned()))];
    let length = |v: &[f64]| u32::try_from(v.len()).unwrap();
    let values = (0..length(lat) * length(lon)).map(f64::from).collect();
    cdf(
        &[("lat", length(lat)), ("lon", length(lon))],
        &[
            Var::new("lat", &[0], Data::Double(lat.to_vec())).with(degrees("degrees_north")),
            Var::new("lon", &[1], Data::Double(lon.to_vec())).with(degrees("degrees_east")),
            Var::new("v", &[0, 1], Data::Double(values)).with(degrees("K")),
        ],
    )
}

/// A file of one variable over 2 latitudes and 4 longitudes, all the globe.
fn tiny(values: [f64; 4]) -> Vec<u8> {
    let degrees = |units: &str| vec![("units", Att::Text(units.to_owned()))];
    let eight = [values, values].concat();
    cdf(
        &[("lat", 2), ("lon", 4)],
        &[
            Var::new("lat", &[0], Data::Double(vec![45.0, -45.0])).with(degrees("degrees_north")),
            Var::new("lon", &[1], Data::Double(vec![0.0, 90.0, 180.0, 270.0]))
                .with(degrees("degrees_east")),
            Var::new("v\u{1b}", &[0, 1], Data::Double(eight)).with(degrees("K")),
        ],
    )
}

#[test]
fn odd_fields_are_drawn_and_spoken_of() {
    let dir = Dir::new("odd-fields");
    dir.write("flat.nc", tiny([7.0; 4]));
    dir.write("empty.nc", tiny([f64::NAN; 4]));
    let (map, said) = draw(&dir, "flat.nc", &["--no-graticule"]);
    assert!(said.contains("the field is constant"), "{said}");
    // The middle of viridis.
    assert!(map.pixels().all(|p| *p == map[(0, 0)]));
    close(map[(0, 0)], [33.0, 145.0, 140.0], 2.0, "middle");
    // A name from the file does not steer the terminal.
    assert!(said.contains("drawing v?,"), "{said:?}");
    // Nor is it offered to be pasted, which would take the name as it is. With
    // two variables the command has to name one.
    let degrees = |units: &str| vec![("units", Att::Text(units.to_owned()))];
    let two = cdf(
        &[("lat", 2), ("lon", 2)],
        &[
            Var::new("lat", &[0], Data::Double(vec![45.0, -45.0])).with(degrees("degrees_north")),
            Var::new("lon", &[1], Data::Double(vec![0.0, 180.0])).with(degrees("degrees_east")),
            Var::new("v\u{1b}", &[0, 1], Data::Double(vec![0.0; 4])),
            Var::new("w", &[0, 1], Data::Double(vec![0.0; 4])),
        ],
    );
    dir.write("two.nc", two);
    let said = info(&dir, &["two.nc"]);
    assert!(said.contains("v? (lat 2"), "{said}");
    assert!(
        !said.contains('\u{1b}') && !said.contains("To draw it"),
        "{said:?}"
    );

    let (map, said) = draw(&dir, "empty.nc", &["--no-graticule"]);
    assert!(said.contains("every value is missing"), "{said}");
    assert!(map.pixels().all(|p| p.0 == BACKGROUND));
}

#[test]
fn a_range_clamps_and_may_run_backwards() {
    let dir = Dir::new("range");
    let flags = ["--no-graticule", "--supersample=1", "--colormap=blue-red"];
    let with = |more: &str| {
        let mut args = flags.to_vec();
        args.push(more);
        draw(&dir, &sample("base.nc"), &args)
    };
    let (narrow, said) = with("--range=40,60");
    assert!(said.contains("the range you gave, 40 to 60 K"), "{said}");
    let (back, said) = with("--range=60,40");
    assert!(said.contains("the colour map is reversed"), "{said}");
    let mut ends = [0; 2];
    for (col, row, lon, lat) in places() {
        let value = field(lat, lon);
        if value < 39.0 {
            close(narrow[(col, row)], RDBU[0], 0.0, "below");
            close(back[(col, row)], RDBU[10], 0.0, "below, backwards");
            ends[0] += 1;
        } else if value > 61.0 {
            close(narrow[(col, row)], RDBU[10], 0.0, "above");
            close(back[(col, row)], RDBU[0], 0.0, "above, backwards");
            ends[1] += 1;
        }
    }
    assert!(ends.iter().all(|&n| n > 10_000), "{ends:?}");
}

#[test]
fn what_cannot_be_asked_is_refused() {
    let dir = Dir::new("refused");
    fs::copy(sample("base.nc"), dir.path("base.nc")).unwrap();
    image::RgbImage::new(8, 4)
        .save(dir.path("world.png"))
        .unwrap();
    let render = |input: &'static str, more: &[&'static str]| {
        let mut args = vec!["render", input, "--width", "50", "-o", "map.png"];
        args.extend(more);
        args
    };
    for (more, want) in [
        (&["--center-lon", "0"][..], "--center-lon is for pictures"),
        (&["--colormap", "rainbow"], "invalid value 'rainbow'"),
        (&["--values", "classes"], "invalid value 'classes'"),
        (&["--range", "3"], "MIN,MAX"),
        (&["--range", "3,3"], "must differ"),
        (&["--range", "nan,3"], "must be numbers"),
        (&["--var", "nope"], "there is no variable of that name"),
        (&["--at", "time=0"], "no extra dimension time"),
        (&["--lat-var", "nope"], "--lat-var nope"),
        (
            &["--values", "categories"],
            "more than 256 different values",
        ),
        (
            &["--colormap", "okabe-ito", "--values", "continuous"],
            "is for categories",
        ),
    ] {
        dir.refuse(&render("base.nc", more), 2, &[want]);
    }
    for more in [
        &["--var", "x"][..],
        &["--at", "time=0"],
        &["--lat-var", "x"],
        &["--lon-var", "x"],
        &["--colormap", "viridis"],
        &["--range", "0,1"],
        &["--values", "continuous"],
    ] {
        dir.refuse(&render("world.png", more), 2, &["are for NetCDF files"]);
    }
    dir.write("c.toml", "var = \"field\"");
    let config = ["--input-config", "c.toml"];
    dir.refuse(&render("world.png", &config), 2, &["are for NetCDF files"]);
    // A file that is not there says so itself.
    dir.refuse(&render("gone.nc", &["--var", "x"]), 1, &["cannot read"]);
    dir.refuse(
        &["render", "base.nc", "--width", "0", "-o", "map.png"],
        2,
        &["cannot draw a 0 x 0 map"],
    );
    // A grid is not written over either.
    fs::copy(sample("base.nc"), dir.path("grid.png")).unwrap();
    dir.refuse(&["render", "grid.png", "-o", "grid.png"], 1, &["grid.png"]);
}

#[test]
fn choices_can_be_saved_and_the_command_line_wins() {
    let dir = Dir::new("config");
    let input = sample("extra-dims.nc");
    let saved = "var = \"field\"\nat = { time = 2, level = 1 }\n\
                 colormap = \"blue-red\"\nrange = [2100, 2200]\n";
    dir.write("world.toml", saved);
    let typed = [
        "--var=field",
        "--at=time=2",
        "--at=level=1",
        "--colormap=blue-red",
        "--range=2100,2200",
    ];
    let config = ["--input-config", "world.toml"];
    let (from_file, said) = draw(&dir, &input, &config);
    assert!(
        said.contains("field (synthetic field) at level=1 at time=2"),
        "{said}"
    );
    let (from_flags, _) = draw(&dir, &input, &typed);
    assert!(from_file == from_flags);

    for flag in [
        "--at=time=0",
        "--colormap=viridis",
        "--range=2000,2300",
        "--var=other_time",
    ] {
        let mut both = config.to_vec();
        both.push(flag);
        let (got, _) = draw(&dir, &input, &both);
        assert!(got != from_file, "{flag}");
        let mut alone = typed.to_vec();
        let key = &flag[..flag.find('=').unwrap()];
        if flag.starts_with("--at") {
            alone[1] = flag;
        } else {
            alone.retain(|f| !f.starts_with(key));
            alone.push(flag);
        }
        let (want, _) = draw(&dir, &input, &alone);
        assert!(got == want, "{flag}");
    }

    // Names of axes, and what the numbers are.
    dir.write(
        "axes.toml",
        "lat-var = \"coord_1\"\nlon-var = \"coord_2\"\n",
    );
    draw(
        &dir,
        &sample("axes-override.nc"),
        &["--input-config", "axes.toml"],
    );
    dir.write("kind.toml", "values = \"continuous\"\n");
    let (_, said) = draw(
        &dir,
        &sample("land-classes.nc"),
        &["--input-config", "kind.toml"],
    );
    assert!(said.contains("drawn as continuous"), "{said}");

    let render = ["render", &input, "-o", "map.png", "--input-config"];
    let refuse = |name: &str, status, want: &str| {
        let mut args = render.to_vec();
        args.push(name);
        dir.refuse(&args, status, &[name, want]);
    };
    dir.write("typo.toml", "colour = \"viridis\"");
    refuse("typo.toml", 1, "unknown field `colour`");
    dir.write("long.toml", "#".repeat((1 << 16) + 1));
    refuse("long.toml", 1, "too long");
    dir.write("full.toml", "#".repeat(1 << 16));
    let full = [
        "--var=field",
        "--at=time=0",
        "--at=level=0",
        "--input-config=full.toml",
    ];
    draw(&dir, &input, &full);
    refuse("gone.toml", 1, "cannot read");
}

/// Runs `mapalicious info`, and gives back what it printed.
#[track_caller]
fn info(dir: &Dir, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_mapalicious"))
        .current_dir(dir.path("."))
        .arg("info")
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// Pastes the command `info` suggests into a shell.
#[cfg(unix)]
#[track_caller]
fn paste(dir: &Dir, said: &str) {
    let (_, command) = said.split_once("\nTo draw it:\n  ").expect(said);
    assert_eq!(command.lines().count(), 1, "{said}");
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_mapalicious"));
    let path = format!("{}:/usr/bin:/bin", binary.parent().unwrap().display());
    let status = std::process::Command::new("sh")
        // Narrow, so that there is no waiting for it.
        .args(["-c", &format!("{} --width 100", command.trim_end())])
        .env("PATH", path)
        .current_dir(dir.path("."))
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&status.stderr);
    assert!(status.status.success(), "{command}: {errors}");
    fs::remove_file(dir.path("map.png")).expect(command);
}

#[cfg(unix)]
#[test]
fn what_info_suggests_draws_when_pasted() {
    let dir = Dir::new("pasted");
    let manifest = manifest();
    let mut pasted = 0;
    for (name, entry) in &manifest {
        let outcome = entry["outcome"].as_str().unwrap();
        if outcome == "invalid" {
            continue;
        }
        let input = sample(name);
        let said = info(&dir, &[&input]);
        if outcome == "unsupported" || name == "axes-override.nc" {
            assert!(!said.contains("To draw it"), "{said}");
        } else {
            paste(&dir, &said);
            pasted += 1;
        }
    }
    assert!(pasted > 40, "{pasted}");

    // The dimensions offered are those of the variable asked about, and only
    // where there is a choice.
    let degrees = |units: &str| vec![("units", Att::Text(units.to_owned()))];
    let zeros = |n| Data::Double(vec![0.0; n]);
    let uneven = cdf(
        &[("lat", 2), ("lon", 2), ("t", 3), ("one", 1)],
        &[
            Var::new("lat", &[0], Data::Double(vec![45.0, -45.0])).with(degrees("degrees_north")),
            Var::new("lon", &[1], Data::Double(vec![0.0, 180.0])).with(degrees("degrees_east")),
            Var::new("a", &[3, 0, 1], zeros(4)),
            Var::new("b", &[2, 0, 1], zeros(12)),
        ],
    );
    dir.write("uneven.nc", uneven);
    let said = info(&dir, &["uneven.nc", "--var", "b"]);
    assert!(
        said.contains("uneven.nc --var b --at t=0 -o map.png"),
        "{said}"
    );
    let said = info(&dir, &["uneven.nc", "--var", "a"]);
    assert!(said.contains("uneven.nc --var a -o map.png"), "{said}");

    // Names a shell would take apart, and choices already made.
    let odd = "it's a $world.nc";
    fs::copy(sample("extra-dims.nc"), dir.path(odd)).unwrap();
    let said = info(&dir, &[odd]);
    assert!(
        said.contains("--var field --at time=0 --at level=0 -o map.png"),
        "{said}"
    );
    paste(&dir, &said);
    let said = info(&dir, &[odd, "--var", "other_time", "--at", "level=1"]);
    assert!(
        said.contains("--var other_time --at level=1 --at time=0 -o map.png"),
        "{said}"
    );
    paste(&dir, &said);

    // What the config settles is left to the config.
    dir.write(
        "my choices.toml",
        "var = \"other_time\"\nat = { time = 1 }\n",
    );
    let said = info(&dir, &[odd, "--input-config", "my choices.toml"]);
    assert!(said.contains("--at level=N, N from 0 to 1"), "{said}");
    assert!(!said.contains("--var NAME"), "{said}");
    assert!(
        said.contains("--input-config 'my choices.toml' --at level=0 -o map.png"),
        "{said}"
    );
    paste(&dir, &said);

    fs::copy(sample("axes-override.nc"), dir.path("-x.nc")).unwrap();
    let said = info(
        &dir,
        &["--lat-var=coord_1", "--lon-var=coord_2", "--", "-x.nc"],
    );
    assert!(
        said.contains("render ./-x.nc --lat-var coord_1 --lon-var coord_2 -o map.png"),
        "{said}"
    );
    paste(&dir, &said);
}
