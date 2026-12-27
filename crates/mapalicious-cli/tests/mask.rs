//! `mapalicious mask`, as a user runs it. What a mask should hold comes from the
//! formulas and masks the fixtures were made with.

// A failed `assert_eq!` would print every byte of two pictures.
#![allow(clippy::manual_assert_eq, reason = "whole pictures")]
#![allow(clippy::cast_precision_loss, reason = "pixel numbers")]

use std::fs;
use std::process::Command;

use image::{DynamicImage, GrayAlphaImage, GrayImage, ImageBuffer, Luma, Rgb, RgbImage, RgbaImage};
use serde_json::Value;

mod dir;
use dir::{Dir, fixture, repo};

/// Writes `mask.png` from these arguments, and gives it and what was said.
#[track_caller]
fn mask_of(dir: &Dir, more: &[&str]) -> (GrayImage, String) {
    let args = [&["mask"], more, &["-o", "mask.png"]].concat();
    let said = dir.succeed(&args);
    (read(dir, "mask.png"), said)
}

/// A mask as written: grey, and nothing but black and white.
#[track_caller]
fn read(dir: &Dir, name: &str) -> GrayImage {
    let DynamicImage::ImageLuma8(mask) = image::open(dir.path(name)).unwrap() else {
        panic!("{name}: not 8-bit grey");
    };
    assert!(
        mask.pixels().all(|p| p.0[0] == 0 || p.0[0] == 255),
        "{name}"
    );
    mask
}

/// The share of the globe's area that is white.
#[allow(clippy::naive_bytecount, reason = "a test")]
fn land_fraction(mask: &GrayImage) -> f64 {
    let (mut land, mut all) = (0.0, 0.0);
    for (row, pixels) in mask.as_raw().chunks(mask.width() as usize).enumerate() {
        let lat = 90.0 - (row as f64 + 0.5) / f64::from(mask.height()) * 180.0;
        let weight = lat.to_radians().cos();
        land += weight * pixels.iter().filter(|&&v| v == 255).count() as f64;
        all += weight * pixels.len() as f64;
    }
    land / all
}

/// A row of a mask's pixels as land and sea.
fn row(mask: &GrayImage, y: u32) -> Vec<bool> {
    (0..mask.width())
        .map(|x| mask.get_pixel(x, y).0[0] == 255)
        .collect()
}

#[test]
fn a_mask_given_comes_back_as_it_was_and_reads_back_the_same() {
    let dir = Dir::new("round-trip");
    let text = fs::read_to_string(repo().join("fixtures/testworlds/manifest.json")).unwrap();
    let manifest: Value = serde_json::from_str(&text).unwrap();
    let worlds = manifest["worlds"].as_object().unwrap();
    assert_eq!(worlds.len(), 7);
    for (name, world) in worlds {
        let picture = fixture(&format!("testworlds/{}", world["image"].as_str().unwrap()));
        let given = fixture(&format!("testworlds/{}", world["mask"].as_str().unwrap()));
        let (mask, said) = mask_of(&dir, &[&picture, "--mask", &given]);
        let want = image::open(&given).unwrap().into_luma8();
        assert!(mask == want, "{name}");
        let fraction = world["land_area_fraction"].as_f64().unwrap();
        assert!((land_fraction(&mask) - fraction).abs() < 1e-12, "{name}");
        let want = format!("{:.1}% of the globe's area", fraction * 100.0);
        assert!(said.contains(&want), "{name}: {said}");
        assert!(said.contains("land from the mask"), "{said}");
        assert!(said.contains("(2048 x 1024, land white)"), "{said}");
        assert!(!said.contains("warning"), "{said}");

        let again = dir.succeed(&["mask", &picture, "--mask", "mask.png", "-o", "again.png"]);
        assert!(read(&dir, "again.png") == mask, "{name}: {again}");
    }
}

#[test]
fn heights_above_the_level_are_land() {
    let dir = Dir::new("heights");
    let picture = fixture("testworlds/synth-height.png");
    let (mask, said) = mask_of(&dir, &[&picture, "--sea-level", "96"]);
    let truth = image::open(fixture("testworlds/synth-height_land.png"))
        .unwrap()
        .into_luma8();
    assert!(mask == truth, "the manifest's rule is grey > 96");
    assert!(said.contains("above level 96 of 0 to 255"), "{said}");

    GrayImage::from_raw(4, 2, vec![0, 96, 97, 255, 0, 0, 0, 0])
        .unwrap()
        .save(dir.path("small.png"))
        .unwrap();
    let (mask, _) = mask_of(&dir, &["small.png", "--sea-level", "96"]);
    assert_eq!(row(&mask, 0), [false, false, true, true]);
    let (mask, said) = mask_of(&dir, &["small.png", "--sea-level", "255"]);
    assert!(mask.pixels().all(|p| p.0[0] == 0));
    assert!(said.contains("warning: hardly any of it is land"), "{said}");
    dir.refuse(
        &["mask", "small.png", "--sea-level", "256", "-o", "no.png"],
        2,
        &["levels 0 to 255"],
    );
}

#[test]
fn sixteen_bit_heights_keep_their_levels() {
    let dir = Dir::new("sixteen");
    ImageBuffer::<Luma<u16>, _>::from_raw(4, 2, vec![999, 1000, 1001, 65535, 0, 0, 0, 0])
        .unwrap()
        .save(dir.path("h.png"))
        .unwrap();
    let (mask, said) = mask_of(&dir, &["h.png", "--sea-level", "1000"]);
    assert_eq!(row(&mask, 0), [false, false, true, true]);
    assert!(said.contains("of 0 to 65535"), "{said}");
}

#[test]
fn a_named_sea_colour_and_its_tolerance() {
    let dir = Dir::new("colour");
    let pixels = [[30, 60, 120], [46, 60, 120], [47, 60, 120], [200, 180, 90]];
    RgbImage::from_fn(4, 2, |x, _| Rgb(pixels[x as usize]))
        .save(dir.path("w.png"))
        .unwrap();
    let (mask, said) = mask_of(&dir, &["w.png", "--sea-color", "#1e3c78"]);
    assert_eq!(row(&mask, 0), [false, false, true, true]);
    assert!(said.contains("within 16 of #1e3c78 is sea"), "{said}");
    let narrow = ["w.png", "--sea-color", "30,60,120", "--sea-tolerance", "15"];
    let (mask, _) = mask_of(&dir, &narrow);
    assert_eq!(row(&mask, 0), [false, true, true, true]);
}

/// An 8 x 4 picture whose western half is clear.
fn half_clear(dir: &Dir, name: &str) {
    RgbaImage::from_fn(8, 4, |x, _| {
        image::Rgba([100, 100, 100, if x < 4 { 0 } else { 255 }])
    })
    .save(dir.path(name))
    .unwrap();
}

#[test]
fn transparency_is_taken_when_it_is_clear_cut() {
    let dir = Dir::new("alpha");
    half_clear(&dir, "a.png");
    let (mask, said) = mask_of(&dir, &["a.png"]);
    let east = [false, false, false, false, true, true, true, true];
    assert_eq!(row(&mask, 0), east);
    assert!(said.contains("the transparency of a.png"), "{said}");

    // It comes before the other ways, which are not quietly dropped.
    for way in [["--sea-level", "50"], ["--sea-color", "#000000"]] {
        dir.refuse(
            &["mask", "a.png", way[0], way[1], "-o", "no.png"],
            2,
            &["transparency already says", "--ignore-alpha"],
        );
    }
    // Set aside, the levels are those stored, under the clear half too.
    let (mask, _) = mask_of(&dir, &["a.png", "--ignore-alpha", "--sea-level", "99"]);
    assert!(mask.pixels().all(|p| p.0[0] == 255));
    let (mask, _) = mask_of(&dir, &["a.png", "--ignore-alpha", "--sea-level", "100"]);
    assert!(mask.pixels().all(|p| p.0[0] == 0));
    // The colours are those shown: clear is white paper.
    let white = ["a.png", "--ignore-alpha", "--sea-color", "#ffffff"];
    let (mask, _) = mask_of(&dir, &white);
    assert_eq!(row(&mask, 0), east);

    // Solid all over there is nothing to say of the transparency, and a mask
    // with an alpha channel is as good as one without.
    RgbaImage::from_pixel(8, 4, image::Rgba([255, 255, 255, 255]))
        .save(dir.path("solid.png"))
        .unwrap();
    let (_, said) = mask_of(&dir, &["solid.png", "--sea-level", "0"]);
    assert!(!said.contains("transparency"), "{said}");
    let (mask, _) = mask_of(&dir, &["a.png", "--mask", "solid.png"]);
    assert!(mask.pixels().all(|p| p.0[0] == 255));

    // Half clear all over is no mask, and is said to be unused.
    GrayAlphaImage::from_pixel(8, 4, image::LumaA([50, 128]))
        .save(dir.path("soft.png"))
        .unwrap();
    dir.refuse(
        &["mask", "soft.png", "-o", "no.png"],
        1,
        &[
            "not clear-cut",
            "shades of grey",
            "--sea-level",
            "--sea-color",
        ],
    );
    let (mask, said) = mask_of(&dir, &["soft.png", "--sea-level", "0"]);
    assert!(mask.pixels().all(|p| p.0[0] == 255));
    assert!(said.contains("not clear-cut"), "{said}");
}

/// The share of the globe on which two masks of one size agree.
fn agreement(a: &GrayImage, b: &GrayImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let same = GrayImage::from_fn(a.width(), a.height(), |x, y| {
        Luma([if a.get_pixel(x, y) == b.get_pixel(x, y) {
            255
        } else {
            0
        }])
    });
    land_fraction(&same)
}

/// The number after "confidence high: " or the like.
#[track_caller]
fn confidence(said: &str, word: &str) -> f64 {
    let after = said
        .split_once(&format!("confidence {word}: "))
        .unwrap_or_else(|| panic!("no confidence {word}: {said}"))
        .1;
    after.split_once(" out of 1").unwrap().0.parse().unwrap()
}

#[test]
fn a_clear_picture_needs_no_telling() {
    let dir = Dir::new("automatic");
    for (name, word, least) in [("vesper", "fair", 0.6), ("synth-political", "fair", 0.6)] {
        let entry = if name == "vesper" { "jpg" } else { "png" };
        let world = fixture(&format!("testworlds/{name}.{entry}"));
        let (mask, said) = mask_of(&dir, &[&world, "--preview", "see.png"]);
        let want = image::open(fixture(&format!("testworlds/{name}_land.png")))
            .unwrap()
            .into_luma8();
        let right = agreement(&mask, &want);
        assert!(right >= 0.97, "{name}: {right}");
        assert!(confidence(&said, word) >= least, "{said}");
        assert!(said.contains("land from the look of"), "{said}");
        assert!(said.contains("unsure: "), "{said}");
        assert!(said.contains("wrote see.png"), "{said}");
    }
}

#[test]
fn what_cannot_be_told_stops_with_the_ways_that_can() {
    let dir = Dir::new("unsure");
    // A height map: grey, so nothing says which level is the sea's.
    let world = fixture("testworlds/synth-height.png");
    let (status, said) = dir.run(&["mask", &world, "-o", "no.png"]);
    assert_eq!(status, 1, "{said}");
    assert!(confidence(&said, "low") < 1e-9, "{said}");
    for want in [
        "against it: it is nearly all shades of grey",
        "mapalicious: error: /",
        "no mask is written",
        "run again with --preview",
        "A grey picture may be a height map: give --sea-level N",
        "--mask",
        "--sea-color",
        "--land-file",
        "--accept-low-confidence",
    ] {
        assert!(said.contains(want), "{want}: {said}");
    }
    assert_eq!(said.matches("--sea-level").count(), 1, "{said}");
    assert!(!dir.files().contains(&"no.png".to_owned()));

    // The preview is written all the same, and what was at -o is left alone.
    dir.write("no.png", "keep me");
    let (status, said) = dir.run(&["mask", &world, "-o", "no.png", "--preview", "see.png"]);
    assert_eq!(status, 1, "{said}");
    assert!(said.contains("wrote see.png"), "{said}");
    assert!(said.contains("look at see.png"), "{said}");
    assert!(dir.files().contains(&"see.png".to_owned()));
    assert_eq!(fs::read(dir.path("no.png")).unwrap(), b"keep me");

    let (mask, said) = mask_of(&dir, &[&world, "--accept-low-confidence"]);
    assert_eq!(mask.dimensions(), (2048, 1024));
    assert!(said.contains("confidence low"), "{said}");
    assert!(said.contains("wrote mask.png"), "{said}");

    // Parchment has no colour that says sea, and is not a grey picture.
    let world = fixture("testworlds/synth-parchment.jpg");
    let (status, said) = dir.run(&["mask", &world, "-o", "no2.png"]);
    assert_eq!(status, 1, "{said}");
    assert!(said.contains("hardly any of it looks like sea"), "{said}");
    assert!(!said.contains("height map: give"), "{said}");
    assert!(said.contains("--sea-level N for a greyscale"), "{said}");
    // It was no test of the user's that went wrong.
    assert!(!said.contains("warning"), "{said}");
}

#[test]
fn accepting_doubt_is_only_for_a_look_that_is_taken() {
    let dir = Dir::new("accept");
    let world = fixture("testworlds/synth-height.png");
    dir.refuse(
        &[
            "mask",
            &world,
            "--sea-level",
            "96",
            "--accept-low-confidence",
            "-o",
            "no.png",
        ],
        2,
        &["cannot be used with"],
    );
    half_clear(&dir, "clear.png");
    dir.refuse(
        &[
            "mask",
            "clear.png",
            "--accept-low-confidence",
            "-o",
            "no.png",
        ],
        2,
        &[
            "--accept-low-confidence is for",
            "this one is from the transparency",
        ],
    );
}

#[test]
fn a_picture_that_is_no_mask_is_refused_with_advice() {
    let dir = Dir::new("not-masks");
    RgbImage::from_pixel(4, 2, Rgb([0, 0, 255]))
        .save(dir.path("colour.png"))
        .unwrap();
    GrayImage::from_fn(16, 8, |x, _| Luma([u8::try_from(x * 16).unwrap()]))
        .save(dir.path("greys.png"))
        .unwrap();
    GrayImage::from_fn(4, 2, |x, _| Luma([u8::from(x > 1)]))
        .save(dir.path("labels.png"))
        .unwrap();
    half_clear(&dir, "clear.png");
    for (mask, why) in [
        ("colour.png", "it has colour"),
        ("greys.png", "too many shades of grey"),
        ("labels.png", "all very dark"),
        ("clear.png", "partly transparent"),
    ] {
        dir.refuse(
            &["mask", "colour.png", "--mask", mask, "-o", "no.png"],
            1,
            &[mask, "not a mask", why],
        );
    }
    dir.refuse(
        &["mask", "colour.png", "--sea-level", "3", "-o", "no.png"],
        2,
        &["greyscale height maps"],
    );
    // A mask of a size of its own is taken as it is, and an odd shape said.
    GrayImage::from_raw(3, 1, vec![255, 0, 0])
        .unwrap()
        .save(dir.path("odd.png"))
        .unwrap();
    let (mask, said) = mask_of(&dir, &["colour.png", "--mask", "odd.png"]);
    assert_eq!((mask.width(), mask.height()), (3, 1));
    assert!(said.contains("odd.png is 3 x 1, not twice"), "{said}");
    assert!(!said.contains("colour.png is"), "{said}");
    let (_, said) = mask_of(&dir, &["odd.png", "--mask", "odd.png"]);
    assert!(said.contains("warning: odd.png is 3 x 1"), "{said}");
}

#[test]
fn options_that_conflict_or_say_nothing_are_refused() {
    let dir = Dir::new("conflicts");
    half_clear(&dir, "w.png");
    let nc = fixture("netcdf/land-fraction.nc");
    let conflicts: &[&[&str]] = &[
        &["--mask", "w.png", "--sea-level", "1"],
        &["--mask", "w.png", "--sea-color", "#000000"],
        &["--mask", "w.png", "--land-file", &nc],
        &["--sea-level", "1", "--sea-color", "#000000"],
        &["--sea-level", "1", "--land-file", &nc],
        &["--sea-color", "#000000", "--land-var", "lsm"],
        &["--sea-level", "1", "--land-when", "> 0"],
    ];
    for flags in conflicts {
        let args = [&["mask", "w.png", "-o", "no.png"], *flags].concat();
        dir.refuse(&args, 2, &["cannot be used with"]);
    }
    for (flags, want) in [
        (&["--sea-tolerance", "3"][..], "--sea-color"),
        (&["--land-var", "lsm"], "give --land-file"),
        (&["--land-when", "> 0"], "give --land-file"),
        (&["--mask", "w.png", "--land-var", "lsm"], "not a picture"),
        (&["--mask", "w.png", "--land-when", "> 0"], "not a picture"),
        (&["--var", "lsm"], "--var is for a NetCDF input"),
        (&["--at", "time=0"], "are for NetCDF files"),
        (&["--lat-var", "lat"], "are for NetCDF files"),
        (&["--land-when", "about 1"], "expected a comparison"),
        (&["--sea-color", "blue"], "expected a colour"),
    ] {
        let args = [&["mask", "w.png", "-o", "no.png"], flags].concat();
        dir.refuse(&args, 2, &[want]);
    }
    for (flags, want) in [
        (
            &["--sea-level", "1"][..],
            "--sea-level and --sea-color are for pictures",
        ),
        (&["--sea-color", "#000000"], "are for pictures"),
        (&["--center-lon", "90"], "gives its own longitudes"),
    ] {
        let args = [&["mask", &nc, "-o", "no.png"], flags].concat();
        dir.refuse(&args, 2, &[want]);
    }
}

#[test]
fn nothing_read_is_written_over_and_names_must_fit() {
    let dir = Dir::new("over");
    half_clear(&dir, "w.png");
    half_clear(&dir, "p.png");
    GrayImage::from_raw(2, 1, vec![255, 0])
        .unwrap()
        .save(dir.path("m.png"))
        .unwrap();
    for (args, status, want) in [
        (&["w.png", "-o", "w.png"][..], 1, "is the input"),
        (
            &["w.png", "-o", "o.png", "--preview", "w.png"],
            1,
            "is the input",
        ),
        (
            &["w.png", "--mask", "m.png", "-o", "./m.png"],
            1,
            "written over",
        ),
        (
            &[
                "w.png",
                "--mask",
                "m.png",
                "-o",
                "o.png",
                "--preview",
                "m.png",
            ],
            1,
            "written over",
        ),
        (
            &["w.png", "-o", "o.png", "--preview", "./o.png"],
            2,
            "are the same",
        ),
        (&["w.png", "-o", "o.jpg"], 2, "written as .png"),
        (&["w.png", "-o", "o.tif"], 2, ".png, .jpg or .jpeg"),
        (
            &["w.png", "-o", "o.png", "--preview", "p.gif"],
            2,
            ".png, .jpg or .jpeg",
        ),
        (&["w.png", "-o", "no/o.png"], 1, "no directory"),
        (&["gone.png", "-o", "o.png"], 1, "cannot read"),
    ] {
        dir.refuse(&[&["mask"], args].concat(), status, &[want]);
    }
    dir.write("bad.png", "not a picture");
    dir.refuse(
        &["mask", "bad.png", "--mask", "m.png", "-o", "o.png"],
        1,
        &["bad.png", "not a PNG"],
    );
}

#[test]
fn a_picture_centred_elsewhere_is_turned_and_so_is_its_mask() {
    let dir = Dir::new("centred");
    // Land in the second of four columns.
    GrayImage::from_raw(4, 2, vec![0, 255, 0, 0, 0, 255, 0, 0])
        .unwrap()
        .save(dir.path("h.png"))
        .unwrap();
    // Its middle is at 90 east, so everything belongs a column further east.
    let want = [false, false, true, false];
    let (mask, _) = mask_of(&dir, &["h.png", "--sea-level", "9", "--center-lon", "90"]);
    assert_eq!(row(&mask, 0), want);
    let (mask, _) = mask_of(&dir, &["h.png", "--mask", "h.png", "--center-lon=90"]);
    assert_eq!(row(&mask, 0), want);
    // And the preview's picture with it: the white column is under the land.
    let args = [
        "h.png",
        "--mask",
        "h.png",
        "--center-lon=90",
        "--preview",
        "p.png",
    ];
    mask_of(&dir, &args);
    let shown = dir.picture("p.png");
    assert_eq!(shown.dimensions(), (1024, 512));
    // White, half and half with the land's orange.
    assert_eq!(shown.get_pixel(640, 100).0, [255, 187, 127]);
    // Black, half and half with the sea's blue.
    assert_eq!(shown.get_pixel(100, 100).0, [0, 15, 55]);
}

#[test]
fn a_preview_shows_the_picture_under_the_mask() {
    let dir = Dir::new("preview");
    half_clear(&dir, "a.png");
    let (_, said) = mask_of(&dir, &["a.png", "--preview", "p.jpg"]);
    assert!(said.contains("wrote p.jpg (1024 x 512)"), "{said}");
    assert_eq!(dir.picture("p.jpg").dimensions(), (1024, 512));
    mask_of(&dir, &["a.png", "--preview", "p.png"]);
    let shown = dir.picture("p.png");
    // Clear shows as white under the sea's blue, and grey under the land's
    // orange.
    assert_eq!(shown.get_pixel(100, 100).0, [127, 142, 182]);
    assert_eq!(shown.get_pixel(900, 100).0, [177, 110, 50]);
}

#[cfg(feature = "netcdf")]
mod netcdf {
    use super::dir::open;
    use super::*;

    fn percent(mask: &GrayImage) -> String {
        format!(
            "{:.1}% of the globe's area is land",
            land_fraction(mask) * 100.0
        )
    }

    fn manifest() -> serde_json::Map<String, Value> {
        let text = fs::read_to_string(fixture("netcdf/manifest.json")).unwrap();
        let mut manifest: Value = serde_json::from_str(&text).unwrap();
        manifest["files"].as_object_mut().unwrap().clone()
    }

    /// The pixel a place falls in.
    fn at(mask: &GrayImage, lat: f64, lon: f64) -> bool {
        let (width, height) = (mask.width(), mask.height());
        let x = ((lon + 180.0) / 360.0 * f64::from(width)).floor();
        let y = ((90.0 - lat) / 180.0 * f64::from(height)).floor();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (x, y) = (x as u32 % width, (y as u32).min(height - 1));
        mask.get_pixel(x, y).0[0] == 255
    }

    /// The places of a `land` entry, or of its wrong variable, that the mask
    /// gets wrong.
    fn wrong(mask: &GrayImage, points: &Value) -> Vec<String> {
        points
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| {
                let (lat, lon) = (p["lat"].as_f64().unwrap(), p["lon"].as_f64().unwrap());
                at(mask, lat, lon) != p["land"].as_bool().unwrap()
            })
            .map(|p| p["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn every_land_entry_of_the_manifest() {
        let dir = Dir::new("netcdf-manifest");
        let mut entries = 0;
        for (name, entry) in manifest() {
            let land = &entry["land"];
            if land.is_null() {
                continue;
            }
            entries += 1;
            let file = fixture(&format!("netcdf/{name}"));
            let var = land["options"]["land_var"].as_str().unwrap();
            let when = land["options"]["land_when"].as_str().unwrap();
            let chosen = [&file, "--land-var", var, "--land-when", when];
            let (mask, said) = mask_of(&dir, &chosen);
            assert_eq!(wrong(&mask, &land["points"]), [""; 0], "{name}");
            // The samples' own cells line up with the mask's pixels; the real
            // grids' are rounded to them.
            let tolerance = entry["tolerance"].as_f64().unwrap().max(1e-6);
            let fraction = land["area_fraction"].as_f64().unwrap();
            let got = land_fraction(&mask);
            println!("{name}: {got} for {fraction}");
            assert!(
                (got - fraction).abs() <= tolerance,
                "{name}: {got} {fraction}"
            );
            assert!(said.contains(&percent(&mask)), "{name}: {said}");
            assert!(said.contains(&format!("land from {var} in ")), "{said}");
            fs::remove_file(dir.path("mask.png")).unwrap();

            let unasked = ["mask", &file, "-o", "mask.png"];
            match land["auto"].as_str() {
                Some("ambiguous") => {
                    dir.refuse(&unasked, 2, &["more than one variable", "mask", "sftlf"]);
                }
                Some(variable) => {
                    let said = dir.succeed(&unasked);
                    assert!(read(&dir, "mask.png") == mask, "{name}: {said}");
                    let want = format!("land from {variable} in ");
                    assert!(said.contains(&want), "{said}");
                    assert!(said.contains("taken because its standard_name is land"));
                    fs::remove_file(dir.path("mask.png")).unwrap();
                }
                None => {
                    assert!(land["auto"].is_null());
                    let want = ["no variable says", "--land-var", "--land-when", var];
                    dir.refuse(&unasked, 2, &want);
                }
            }

            let trap = &land["wrong_variable"];
            if !trap.is_null() {
                let var = trap["land_var"].as_str().unwrap();
                let (mask, _) = mask_of(&dir, &[&file, "--land-var", var, "--land-when", "== 1"]);
                assert_eq!(wrong(&mask, &trap["points"]), [""; 0], "{name}");
                assert!(!wrong(&mask, &land["points"]).is_empty(), "{name}");
                fs::remove_file(dir.path("mask.png")).unwrap();
            }
        }
        assert_eq!(entries, 12);
    }

    #[test]
    fn a_netcdf_mask_for_a_picture_by_either_option() {
        let dir = Dir::new("netcdf-beside");
        half_clear(&dir, "w.png");
        let nc = fixture("netcdf/land-binary-mask.nc");
        let (want, _) = mask_of(&dir, &[&nc]);
        assert_eq!((want.width(), want.height()), (2160, 1080));
        for way in ["--mask", "--land-file"] {
            // The picture's own transparency is not asked.
            let (mask, said) = mask_of(&dir, &["w.png", way, &nc, "--preview", "p.png"]);
            assert!(mask == want, "{way}: {said}");
            assert_eq!(dir.picture("p.png").dimensions(), (2048, 1024));
        }
        dir.refuse(
            &["mask", "w.png", "--land-file", "w.png", "-o", "no.png"],
            1,
            &["w.png", "NetCDF"],
        );
    }

    #[test]
    fn the_config_saves_the_choices_and_the_command_line_wins() {
        let dir = Dir::new("netcdf-config");
        fs::create_dir(dir.path("set")).unwrap();
        fs::copy(fixture("netcdf/land-classes.nc"), dir.path("set/land.nc")).unwrap();
        // The file is found beside the config, not where the command is run.
        dir.write(
            "set/land.toml",
            "land-file = \"land.nc\"\nland-var = \"surface_class\"\nland-when = \"== 1\"\n",
        );
        half_clear(&dir, "w.png");
        let nc = fixture("netcdf/land-classes.nc");
        let (want, _) = mask_of(
            &dir,
            &[&nc, "--land-var", "surface_class", "--land-when=== 1"],
        );
        let config = ["--input-config", "set/land.toml"];
        let (mask, said) = mask_of(&dir, &[&["w.png"], &config[..]].concat());
        assert!(mask == want, "{said}");

        let more = [&["w.png", "--land-when", "!= 1"], &config[..]].concat();
        let (mask, said) = mask_of(&dir, &more);
        assert!(said.contains("where != 1"), "{said}");
        assert!(mask.pixels().zip(want.pixels()).all(|(a, b)| a != b));

        let more = [&["w.png", "--land-var", "nothing"], &config[..]].concat();
        let args = [&["mask"], &more[..], &["-o", "no.png"]].concat();
        dir.refuse(
            &args,
            2,
            &["--land-var nothing", "no variable of that name"],
        );

        // Another way of telling land, asked for by name, sets these aside.
        for way in [["--sea-level", "50"], ["--sea-color", "#000000"]] {
            let more = [&["w.png", "--ignore-alpha"], &way[..], &config[..]].concat();
            let (_, said) = mask_of(&dir, &more);
            assert!(said.contains("of w.png"), "{said}");
        }
        let given = [&["w.png", "--mask", "mask.png"], &config[..]].concat();
        let said = dir.succeed(&[&["mask"], &given[..], &["-o", "two.png"]].concat());
        assert!(said.contains("land from the mask mask.png"), "{said}");
        let given = [&["w.png", "--mask", &nc], &config[..]].concat();
        let (_, said) = mask_of(&dir, &given);
        assert!(said.contains("land-classes.nc where == 1"), "{said}");

        // With no NetCDF file in it at all, a config says nothing.
        dir.write("plain.toml", "var = \"x\"\n");
        dir.refuse(
            &[
                "mask",
                "w.png",
                "--mask",
                "mask.png",
                "--input-config",
                "plain.toml",
                "-o",
                "no.png",
            ],
            2,
            &["are for NetCDF files"],
        );
    }

    use super::cdf::{Att, Data, Var, cdf};

    /// An 8 x 4 grid over the whole globe or its eastern half, with `values`
    /// row by row from the north.
    fn grid(longitudes: u32, values: Vec<f64>, attributes: Vec<(&'static str, Att)>) -> Vec<u8> {
        let lon: Vec<f64> = (0..longitudes)
            .map(|c| if longitudes == 8 { -157.5 } else { 22.5 } + 45.0 * f64::from(c))
            .collect();
        cdf(
            &[("lat", 4), ("lon", longitudes)],
            &[
                Var::new("lat", &[0], Data::Double(vec![67.5, 22.5, -22.5, -67.5])),
                Var::new("lon", &[1], Data::Double(lon)),
                Var::new("v", &[0, 1], Data::Double(values)).with(attributes),
            ],
        )
    }

    fn text(value: &str) -> Att {
        Att::Text(value.to_owned())
    }

    #[test]
    fn cells_without_data_and_places_off_the_grid_are_sea() {
        let dir = Dir::new("netcdf-missing");
        let mut values = vec![1.0; 32];
        values[0] = -9.0;
        let attributes = vec![("missing_value", Att::Double(vec![-9.0]))];
        dir.write("missing.nc", grid(8, values, attributes));
        // Even a test that the marker would pass.
        let args = ["missing.nc", "--land-var", "v", "--land-when", "!= 0"];
        let (mask, said) = mask_of(&dir, &args);
        assert!(!at(&mask, 67.5, -157.5) && at(&mask, 67.5, -112.5));
        assert!(
            said.contains("1 of 32 cells are missing, and count as sea"),
            "{said}"
        );
        assert!(!said.contains("cover the whole globe"), "{said}");

        dir.write("half.nc", grid(4, vec![1.0; 16], Vec::new()));
        let (mask, said) = mask_of(&dir, &["half.nc", "--land-var", "v", "--land-when", "> 0"]);
        assert!(at(&mask, 0.0, 90.0) && !at(&mask, 0.0, -90.0));
        assert!((land_fraction(&mask) - 0.5).abs() < 1e-12);
        assert!(
            said.contains("the 50.0% of its area that it does not reach"),
            "{said}"
        );
        assert!(!said.contains("missing"), "{said}");
    }

    #[test]
    fn a_declared_fraction_is_halved_by_its_units() {
        let dir = Dir::new("netcdf-fraction");
        let values = |of: f64| {
            (0..32)
                .map(|i| of * f64::from(i) / 31.0)
                .collect::<Vec<_>>()
        };
        let fraction = |units: Option<&str>| {
            let mut attributes = vec![("standard_name", text("land_area_fraction"))];
            attributes.extend(units.map(|u| ("units", text(u))));
            attributes
        };
        for (units, of, test) in [
            (Some("1"), 1.0, ">= 0.5"),
            (None, 1.0, ">= 0.5"),
            (Some("%"), 100.0, ">= 50"),
            (Some("percent"), 100.0, ">= 50"),
        ] {
            dir.write("f.nc", grid(8, values(of), fraction(units)));
            let (mask, said) = mask_of(&dir, &["f.nc"]);
            assert!(said.contains(&format!("v in f.nc where {test}")), "{said}");
            // The values rise through the half at the middle of the grid.
            assert!(
                !at(&mask, 22.5, 157.5) && at(&mask, -22.5, -157.5),
                "{said}"
            );
        }
        for (units, of) in [(Some("1"), 100.0), (None, 2.0), (Some("km2"), 1.0)] {
            dir.write("f.nc", grid(8, values(of), fraction(units)));
            let args = ["mask", "f.nc", "-o", "no.png"];
            dir.refuse(&args, 2, &["unclear what is half", "--land-when"]);
        }
        // A test given overrules what is declared.
        let (mask, _) = mask_of(&dir, &["f.nc", "--land-when", "> 0.99"]);
        assert!((land_fraction(&mask) - 0.0).abs() > 0.0 && !at(&mask, -22.5, -157.5));
    }

    #[test]
    fn a_variable_that_declares_nothing_needs_a_test() {
        let dir = Dir::new("netcdf-test");
        let values = (0..32).map(f64::from).collect();
        dir.write(
            "v.nc",
            grid(8, values, vec![("long_name", text("land\u{1b}height"))]),
        );
        dir.refuse(
            &["mask", "v.nc", "--land-var", "v", "-o", "no.png"],
            2,
            &["give --land-when", "values from 0 to 31"],
        );
        let (_, said) = dir.run(&["mask", "v.nc", "-o", "no.png"]);
        assert!(said.contains("\n  v: land height"), "{said:?}");
        dir.refuse(
            &["mask", "v.nc", "--land-var", "lat", "-o", "no.png"],
            2,
            &["--land-var lat: it is a coordinate", "can be one of", "  v"],
        );
        let none = fixture("netcdf/unsupported-curvilinear.nc");
        dir.refuse(
            &["mask", &none, "-o", "no.png"],
            1,
            &["no land in it", "curvilinear"],
        );
    }

    #[test]
    fn many_candidates_are_cut_short_and_likely_ones_put_alone() {
        let dir = Dir::new("netcdf-many");
        let mut vars = vec![
            Var::new("lat", &[0], Data::Double(vec![45.0, -45.0])),
            Var::new("lon", &[1], Data::Double(vec![-90.0, 90.0])),
        ];
        let names: Vec<String> = (0..10).map(|i| format!("field{i}")).collect();
        let long = "w".repeat(150);
        for name in &names {
            vars.push(
                Var::new(name, &[0, 1], Data::Double(vec![0.0; 4]))
                    .with(vec![("long_name", text(&long))]),
            );
        }
        dir.write("many.nc", cdf(&[("lat", 2), ("lon", 2)], &vars));
        let (status, said) = dir.run(&["mask", "many.nc", "-o", "no.png"]);
        assert_eq!(status, 2, "{said}");
        assert!(
            said.contains("field7:") && !said.contains("field8"),
            "{said}"
        );
        assert!(said.contains("and 2 more"), "{said}");
        dir.write("eight.nc", cdf(&[("lat", 2), ("lon", 2)], &vars[..10]));
        let (_, eight) = dir.run(&["mask", "eight.nc", "-o", "no.png"]);
        assert!(
            eight.contains("field7:") && !eight.contains(" more"),
            "{eight}"
        );
        assert!(said.contains(&format!("{}...", "w".repeat(100))), "{said}");
        assert!(!said.contains(&"w".repeat(101)), "{said}");
        vars.push(Var::new("orography", &[0, 1], Data::Double(vec![0.0; 4])));
        dir.write("many.nc", cdf(&[("lat", 2), ("lon", 2)], &vars));
        let (_, said) = dir.run(&["mask", "many.nc", "-o", "no.png"]);
        assert!(
            said.contains("orography") && !said.contains("field"),
            "{said}"
        );
    }

    #[test]
    fn extra_dimensions_are_chosen_with_at() {
        let dir = Dir::new("netcdf-at");
        let nc = fixture("netcdf/extra-dims.nc");
        let chosen = [nc.as_str(), "--land-var", "field", "--land-when", "> 1050"];
        let args = [&["mask"], &chosen[..], &["-o", "no.png"]].concat();
        dir.refuse(&args, 2, &["for field", "--at time=N", "--at level=N"]);
        let more = [&args[..], &["--at", "height=0"]].concat();
        dir.refuse(&more, 2, &["--at height=0: there is no dimension height"]);
        // The field is 0 to 100 plus 1000 for each time and 100 for each level.
        let more = [&chosen[..], &["--at", "time=1", "--at", "level=0"]].concat();
        let (_, said) = mask_of(&dir, &more);
        assert!(
            said.contains("where > 1050 at time=1 at level=0")
                || said.contains("at time=1 at level=0 where > 1050"),
            "{said}"
        );
    }

    #[test]
    fn at_is_shared_out_between_the_variables() {
        let dir = Dir::new("netcdf-at-each");
        let values = |of: [i32; 2]| Data::Int([[of[0]; 4], [of[1]; 4]].concat());
        dir.write(
            "f.nc",
            cdf(
                &[("time", 2), ("level", 2), ("lat", 2), ("lon", 2)],
                &[
                    Var::new("lat", &[2], Data::Double(vec![45.0, -45.0])),
                    Var::new("lon", &[3], Data::Double(vec![-90.0, 90.0])),
                    Var::new("a", &[0, 2, 3], values([0, 1])),
                    Var::new("b", &[1, 2, 3], values([1, 0])),
                ],
            ),
        );
        let args = ["f.nc", "--land-var", "a", "--land-when", "== 1"];
        let at = ["--at", "time=1", "--at", "level=1"];
        let (mask, said) = mask_of(&dir, &[&args[..], &at].concat());
        assert!(mask.pixels().all(|p| p.0[0] == 255), "{said}");
        let preview = ["--var", "b", "--preview", "p.png"];
        let (_, said) = mask_of(&dir, &[&args[..], &at, &preview].concat());
        assert!(said.contains("drawing b"), "{said}");
    }

    #[test]
    fn a_grid_short_of_a_pole_says_how_much_of_the_area_it_misses() {
        let dir = Dir::new("netcdf-short");
        // Rows reaching from 90 down to 0.
        dir.write(
            "north.nc",
            cdf(
                &[("lat", 2), ("lon", 4)],
                &[
                    Var::new("lat", &[0], Data::Double(vec![67.5, 22.5])),
                    Var::new("lon", &[1], Data::Double(vec![-135.0, -45.0, 45.0, 135.0])),
                    Var::new("v", &[0, 1], Data::Double(vec![1.0; 8])),
                ],
            ),
        );
        let (mask, said) = mask_of(&dir, &["north.nc", "--land-var", "v", "--land-when", "> 0"]);
        assert!(at(&mask, 1.0, 0.0) && !at(&mask, -1.0, 0.0));
        assert!(said.contains("the 50.0% of its area"), "{said}");
    }

    #[test]
    fn var_is_for_the_previews_picture_alone() {
        let dir = Dir::new("netcdf-var");
        let nc = fixture("netcdf/land-trap.nc");
        let land = [&nc, "--land-var", "surface_class", "--land-when", "== 1"];
        let args = [
            &["mask"],
            &land[..],
            &["--var", "land_mask", "-o", "no.png"],
        ]
        .concat();
        dir.refuse(&args, 2, &["--preview", "--land-var"]);

        // Without it the preview is of the land variable, though the file holds
        // others; with it, of that one. The mask is the same.
        let (mask, said) = mask_of(&dir, &[&land[..], &["--preview", "p.png"]].concat());
        assert!(said.contains("drawing surface_class"), "{said}");
        let own = dir.picture("p.png");
        let more = [&land[..], &["--preview", "p.png", "--var", "land_mask"]].concat();
        let (again, said) = mask_of(&dir, &more);
        assert!(said.contains("drawing land_mask"), "{said}");
        assert!(again == mask && dir.picture("p.png") != own);
    }

    #[test]
    fn info_says_where_a_mask_could_come_from() {
        for (file, want) in [
            ("land-binary-mask.nc", "Land: mask says it is land"),
            ("land-two-candidates.nc", "Land: mask, sftlf each say"),
            ("land-trap.nc", "perhaps one of land_mask, surface_class,"),
        ] {
            let path = fixture(&format!("netcdf/{file}"));
            let out = assert_cmd::Command::new(env!("CARGO_BIN_EXE_mapalicious"))
                .args(["info", &path])
                .output()
                .unwrap();
            let said = String::from_utf8(out.stdout).unwrap().replace("\n  ", " ");
            assert!(said.contains(want), "{file}: {said}");
        }
    }

    /// Local only: the mask of the coarse climate grid against the base map's
    /// own, which was made at full resolution from the mesh.
    #[test]
    fn vespers_planet_file_agrees_with_its_true_mask() {
        let refs = repo().join("refs/exoplasim-T42");
        let (planet, truth) = (
            refs.join("planet.nc"),
            refs.join("basemap/land_equirectangular.png"),
        );
        if !planet.exists() || !truth.exists() {
            eprintln!("skipped: no refs/");
            return;
        }
        let dir = Dir::new("netcdf-vesper");
        let planet = planet.to_str().unwrap();
        let args = [planet, "--land-var", "surface_class", "--land-when", "== 1"];
        let (mask, _) = mask_of(&dir, &args);
        let truth = open(&truth);
        let (mut agree, mut all) = (0.0, 0.0);
        for (x, y, pixel) in truth.enumerate_pixels() {
            let lat = 90.0 - (f64::from(y) + 0.5) / f64::from(truth.height()) * 180.0;
            let lon = (f64::from(x) + 0.5) / f64::from(truth.width()) * 360.0 - 180.0;
            let weight = lat.to_radians().cos();
            agree += weight * f64::from(at(&mask, lat, lon) == (pixel.0[0] > 127));
            all += weight;
        }
        println!(
            "land {} for the true mask's, agreeing over {} of the area",
            land_fraction(&mask),
            agree / all
        );
        assert!(agree / all > 0.9);
        assert!((0.35..0.5).contains(&land_fraction(&mask)));
    }
}

#[cfg(feature = "netcdf")]
#[allow(dead_code, reason = "netcdf.rs uses the rest")]
mod cdf;

/// How far a pixel of a 512 by 256 picture is from a longitude on the equator,
/// in degrees.
fn from_equator(x: u32, y: u32, lon: f64) -> f64 {
    let east = ((f64::from(x) + 0.5) / 512.0 * 360.0 - 180.0 - lon).to_radians();
    let north = (90.0 - (f64::from(y) + 0.5) / 256.0 * 180.0).to_radians();
    (north.cos() * east.cos())
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

/// A blue sea with a green island, a disc of ice that ends sharply and one that
/// fades out, as `ice.png`.
fn ice_floes(dir: &Dir) {
    let (sea, green, ice) = ([30, 70, 150], [90, 140, 60], [242, 244, 246]);
    RgbImage::from_fn(512, 256, |x, y| {
        let near = |lon| from_equator(x, y, lon);
        if near(0.0) < 35.0 {
            Rgb(green)
        } else if near(120.0) < 25.0 {
            Rgb(ice)
        } else {
            let white = ((26.0 - near(-120.0)) / 12.0).clamp(0.0, 1.0);
            Rgb([0, 1, 2].map(|k| {
                let mixed = f64::from(sea[k]) * (1.0 - white) + f64::from(ice[k]) * white;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let byte = mixed.round() as u8;
                byte
            }))
        }
    })
    .save(dir.path("ice.png"))
    .unwrap();
}

#[test]
fn ice_is_taken_for_land_or_sea_as_asked() {
    let dir = Dir::new("ice");
    ice_floes(&dir);
    // The middles of the island, the sharp floe and the soft one.
    let middles = |mask: &GrayImage| [256, 427, 85].map(|x| mask.get_pixel(x, 128).0[0] == 255);
    for (ice, want, note) in [
        (None, [true, true, false], None),
        (
            Some("land"),
            [true, true, true],
            Some("ice is taken for land, as --ice asks"),
        ),
        (
            Some("sea"),
            [true, false, false],
            Some("ice is taken for sea, as --ice asks"),
        ),
    ] {
        let mut args = vec!["ice.png", "--accept-low-confidence"];
        args.extend(ice.iter().flat_map(|&ice| ["--ice", ice]));
        let (mask, said) = mask_of(&dir, &args);
        assert_eq!(middles(&mask), want, "{ice:?}: {said}");
        match note {
            Some(note) => assert!(said.contains(note), "{said}"),
            None => assert!(!said.contains("--ice"), "{said}"),
        }
    }
    // The other commands that find land: the sharp floe is a fifth of it.
    let land = |ice: &str| -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_mapalicious"))
            .current_dir(&dir.0)
            .args(["measure", "ice.png", "--accept-low-confidence", "--json"])
            .args(["--ice", ice])
            .output()
            .unwrap();
        assert!(out.status.success());
        let printed = String::from_utf8(out.stdout).unwrap();
        serde_json::from_str::<Value>(&printed).unwrap()["land"].clone()
    };
    assert_ne!(land("land"), land("sea"));
    let said = dir.succeed(&[
        "solve",
        "ice.png",
        "--trials",
        "100",
        "--accept-low-confidence",
        "--ice",
        "sea",
        "-o",
        "o.json",
    ]);
    assert!(said.contains("ice is taken for sea"), "{said}");
}

#[test]
fn ice_is_only_chosen_for_a_look_that_finds_some() {
    let dir = Dir::new("ice-refused");
    let world = fixture("testworlds/synth-height.png");
    dir.refuse(
        &[
            "mask",
            &world,
            "--sea-level",
            "96",
            "--ice",
            "sea",
            "-o",
            "no.png",
        ],
        2,
        &["cannot be used with"],
    );
    half_clear(&dir, "clear.png");
    dir.refuse(
        &["mask", "clear.png", "--ice", "land", "-o", "no.png"],
        2,
        &["--ice is for", "this one is from the transparency"],
    );
    RgbImage::from_fn(512, 256, |x, y| {
        if from_equator(x, y, 0.0) < 35.0 {
            Rgb([90, 140, 60])
        } else {
            Rgb([30, 70, 150])
        }
    })
    .save(dir.path("bare.png"))
    .unwrap();
    let (_, said) = mask_of(&dir, &["bare.png", "--ice", "sea"]);
    assert!(
        said.contains("no ice was found, so --ice changes nothing"),
        "{said}"
    );
}
