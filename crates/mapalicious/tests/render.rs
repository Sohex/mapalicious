//! The renderer against the Python's pictures.

mod support;
#[path = "support/unsmoothed.rs"]
mod unsmoothed;

use std::time::Instant;

use mapalicious::{
    Image, Map, Orientation, Projection, RenderOptions, TetraRect, lonlat_from_vector, render,
};
use support::{refs_dir, repo_root};
use unsmoothed::Unsmoothed;

/// An image file's RGB pixels.
struct Picture {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

fn open(path: &std::path::Path) -> Picture {
    let mut reader =
        image::ImageReader::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // The full-size base map is past the decoder's default limit.
    reader.no_limits();
    let image = reader
        .decode()
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .into_rgb8();
    Picture {
        width: image.width() as usize,
        height: image.height() as usize,
        data: image.into_raw(),
    }
}

fn json(path: &str) -> serde_json::Value {
    let path = repo_root().join(path);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap()
}

fn orientation(quaternion: &serde_json::Value) -> Orientation {
    let q: Vec<f64> = quaternion
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_f64().unwrap())
        .collect();
    Orientation::new(q[0], q[1], q[2], q[3]).unwrap()
}

/// How far two pictures are apart. A pixel's difference is that of its worst
/// channel, as in `tools/reference/check_published.py`.
#[derive(Debug)]
struct Difference {
    pixels: usize,
    max: u8,
}

fn difference(got: &Map, want: &Picture) -> Difference {
    assert_eq!((got.width, got.height), (want.width, want.height));
    let (mut pixels, mut max) = (0, 0);
    let pairs = got
        .data
        .as_chunks::<3>()
        .0
        .iter()
        .zip(want.data.as_chunks::<3>().0);
    for (a, b) in pairs {
        let worst = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        pixels += usize::from(worst > 0);
        max = max.max(worst);
    }
    Difference { pixels, max }
}

fn draw(
    source: &Picture,
    projection: &dyn Projection,
    quaternion: &serde_json::Value,
    options: &RenderOptions,
) -> Map {
    let image = Image::new(source.width, source.height, &source.data).unwrap();
    render(&image, projection, orientation(quaternion), options).unwrap()
}

fn check(
    source: &str,
    quaternion: &serde_json::Value,
    graticule: Option<f64>,
    want: &str,
) -> Difference {
    let options = RenderOptions {
        width: 1000,
        graticule,
        ..RenderOptions::default()
    };
    let source = open(&repo_root().join(source));
    let got = draw(&source, &TetraRect::new(), quaternion, &options);
    let found = difference(&got, &open(&repo_root().join(want)));
    println!("{want}: {found:?}");
    found
}

/// The synthetic world is a PNG, so the pixels going in are the Python's.
#[test]
fn a_png_world_is_drawn_as_the_python_draws_it() {
    let manifest = json("fixtures/solver/manifest.json");
    let quaternion = &manifest["synthetic"]["tetra-rect"]["quaternion"];
    for (graticule, name) in [(Some(30.0), "tetra-rect"), (None, "tetra-rect_plain")] {
        let found = check(
            "fixtures/worlds/synthetic.png",
            quaternion,
            graticule,
            &format!("fixtures/renders/synthetic/{name}.png"),
        );
        assert_eq!(found.pixels, 0, "{name}: {found:?}");
    }
}

/// These are JPEGs. The decoder here and the libjpeg behind the Python's Pillow
/// agree on every pixel of them today, but need not: the margin, one level on a
/// pixel in a thousand, is for a decoder update.
#[test]
fn a_jpeg_world_is_drawn_as_the_python_draws_it() {
    let manifest = json("fixtures/renders-worlds/manifest.json");
    for name in ["vesper", "earth-blue-marble"] {
        let found = check(
            &format!("fixtures/testworlds/{name}.jpg"),
            &manifest[name]["quaternion"],
            Some(30.0),
            &format!("fixtures/renders-worlds/{name}_tetra-rect.png"),
        );
        assert!(found.max <= 1 && found.pixels <= 577, "{name}: {found:?}");
    }
}

/// The process's peak resident memory in MiB, where Linux says.
fn peak_mib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? / 1024)
}

/// The published map, at full size, drawn with the map it was made with. Run it with
/// `cargo test --release -p mapalicious --features rayon --test render -- --ignored --nocapture`.
#[test]
#[ignore = "full size: needs refs/ and a release build"]
#[allow(clippy::cast_precision_loss, reason = "pixel coordinates")]
fn the_published_map_differs_only_where_it_was_wrong() {
    let Some(refs) = refs_dir(&repo_root()) else {
        return;
    };
    let basemap = refs.join("basemap");
    let provenance = json("refs/exoplasim-T42/basemap/provenance.json");
    let source = open(&basemap.join("basemap_equirectangular.png"));
    let want = open(&basemap.join("vesper_authagraph.png"));
    let quaternion = &provenance["tetrahedron"]["quaternion"];

    // Start the peak again from what is held now: the decoded pictures.
    let reset = std::fs::write("/proc/self/clear_refs", "5").is_ok();
    let held = peak_mib();
    let map = Unsmoothed::new();
    let start = Instant::now();
    let got = draw(&source, &map, quaternion, &RenderOptions::default());
    let taken = start.elapsed();
    println!(
        "rendered in {taken:.2?}; peak {:?} MiB, {held:?} MiB before (reset: {reset})",
        peak_mib()
    );

    // The published map has upstream's flaws, which are put right here. It
    // truncated colours, so rounding them gives the same or one level more. And
    // it left out most of the antimeridian and the lines close to the poles,
    // so only there may a pixel differ by more.
    let turn = orientation(quaternion);
    let e = map.extent();
    let (mut redrawn, mut elsewhere) = (0, 0);
    let pixels = got
        .data
        .as_chunks::<3>()
        .0
        .iter()
        .zip(want.data.as_chunks::<3>().0);
    for (i, (a, b)) in pixels.enumerate() {
        let worst = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        let higher = a.iter().zip(b).all(|(a, b)| a >= b);
        if worst <= 1 && higher {
            continue;
        }
        let x = e.x_min + ((i % got.width) as f64 + 0.5) / got.width as f64 * (e.x_max - e.x_min);
        let y = e.y_max - ((i / got.width) as f64 + 0.5) / got.height as f64 * (e.y_max - e.y_min);
        let v = map.inverse(x, y).expect("on the rectangle");
        let (lon, lat) = lonlat_from_vector(turn.rotate(v));
        // Degrees of arc from the antimeridian and from a pole.
        let from_cut = (180.0 - lon.abs()) * lat.to_radians().cos();
        if from_cut.min(90.0 - lat.abs()) < 0.25 {
            redrawn += usize::from(worst > 1);
        } else {
            elsewhere += 1;
        }
    }
    println!("{redrawn} pixels redrawn near the antimeridian and poles, {elsewhere} elsewhere");
    assert_eq!(elsewhere, 0);
    assert!((4000..5000).contains(&redrawn), "{redrawn}");
}

/// Bilinear lookup of the source at the direction a unit vector points, written
/// here so that the reference below owes nothing to the renderer.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "pixel coordinates"
)]
fn look_up(source: &Picture, v: [f64; 3]) -> [f64; 3] {
    let (lon, lat) = lonlat_from_vector(v);
    let col = ((lon + 180.0) / 360.0 * source.width as f64 - 0.5).rem_euclid(source.width as f64);
    let row =
        ((90.0 - lat) / 180.0 * source.height as f64 - 0.5).clamp(0.0, (source.height - 1) as f64);
    let mut sum = [0.0; 3];
    for (r, wr) in [
        (row.floor(), 1.0 - row.fract()),
        (row.floor() + 1.0, row.fract()),
    ] {
        for (c, wc) in [
            (col.floor(), 1.0 - col.fract()),
            (col.floor() + 1.0, col.fract()),
        ] {
            let at = (r as usize).min(source.height - 1) * source.width + c as usize % source.width;
            for (total, &value) in sum.iter_mut().zip(&source.data[at * 3..][..3]) {
                *total += f64::from(value) * wr * wc;
            }
        }
    }
    sum
}

/// What each pixel of a small tetrahedral map should be: the mean of the source
/// over `n` x `n` points of it.
#[allow(
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "pixel coordinates"
)]
fn brute_force(
    source: &Picture,
    orientation: Orientation,
    (width, height): (usize, usize),
    n: usize,
) -> Vec<[f64; 3]> {
    let map = TetraRect::new();
    let e = map.extent();
    let at = |i: usize, cells: usize| (i as f64 + 0.5) / (cells * n) as f64;
    (0..width * height)
        .map(|pixel| {
            let mut sum = [0.0; 3];
            for r in 0..n {
                for c in 0..n {
                    let x = e.x_min + at(pixel % width * n + c, width) * (e.x_max - e.x_min);
                    let y = e.y_max - at(pixel / width * n + r, height) * (e.y_max - e.y_min);
                    let v = map.inverse(x, y).expect("on the rectangle");
                    let colour = look_up(source, orientation.rotate(v));
                    for (total, value) in sum.iter_mut().zip(colour) {
                        *total += value;
                    }
                }
            }
            sum.map(|total| total / (n * n) as f64)
        })
        .collect()
}

/// The root mean square error of the picture alone, in levels.
#[allow(clippy::cast_precision_loss, reason = "pixel counts are small")]
fn error(
    source: &Picture,
    orientation: Orientation,
    width: usize,
    supersample: Option<usize>,
    reference: &[[f64; 3]],
) -> f64 {
    let options = RenderOptions {
        width,
        supersample,
        graticule: None,
        outline: false,
        ..RenderOptions::default()
    };
    let image = Image::new(source.width, source.height, &source.data).unwrap();
    let got = render(&image, &TetraRect::new(), orientation, &options).unwrap();
    assert_eq!(got.width * got.height, reference.len());
    let total: f64 = got
        .data
        .as_chunks::<3>()
        .0
        .iter()
        .zip(reference)
        .flat_map(|(got, want)| (0..3).map(|k| (f64::from(got[k]) - want[k]).powi(2)))
        .sum();
    (total / (3 * reference.len()) as f64).sqrt()
}

/// The height of a tetrahedral map: its width over the square root of 3.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a small picture"
)]
fn tall(width: usize) -> usize {
    (width as f64 / 3.0_f64.sqrt()).round() as usize
}

/// Small maps of a real world, against brute force: at 320 wide the renderer
/// takes more samples, and at 160 it averages the source down as well.
#[test]
fn a_small_map_averages_the_source_under_each_pixel() {
    let manifest = json("fixtures/renders-worlds/manifest.json");
    let source = open(&repo_root().join("fixtures/testworlds/vesper.jpg"));
    let turn = orientation(&manifest["vesper"]["quaternion"]);
    for (width, limit) in [(160, 0.56), (320, 0.39)] {
        let reference = brute_force(&source, turn, (width, tall(width)), 16);
        let auto = error(&source, turn, width, None, &reference);
        let two = error(&source, turn, width, Some(2), &reference);
        println!("{width}: {auto:.3} levels, {two:.3} with 2 x 2 samples");
        assert!(
            auto < limit && two > 7.0 * auto,
            "{width}: {auto} and {two}"
        );
    }
}

/// The errors of small maps from the full-size source. Run it as the test above
/// is run.
#[test]
#[ignore = "full size: needs refs/ and a release build"]
fn thumbnails_of_the_full_size_map() {
    let Some(refs) = refs_dir(&repo_root()) else {
        return;
    };
    let provenance = json("refs/exoplasim-T42/basemap/provenance.json");
    let turn = orientation(&provenance["tetrahedron"]["quaternion"]);
    let source = open(&refs.join("basemap/basemap_equirectangular.png"));
    for (width, n) in [(200, 48), (400, 24), (1000, 12), (4000, 4)] {
        let reference = brute_force(&source, turn, (width, tall(width)), n);
        let auto = error(&source, turn, width, None, &reference);
        let two = error(&source, turn, width, Some(2), &reference);
        let options = RenderOptions {
            width,
            ..RenderOptions::default()
        };
        let start = Instant::now();
        draw(
            &source,
            &TetraRect::new(),
            &provenance["tetrahedron"]["quaternion"],
            &options,
        );
        println!(
            "{width}: {auto:.3} levels ({two:.3} with 2 x 2 samples), drawn in {:.2?}",
            start.elapsed()
        );
    }
}
