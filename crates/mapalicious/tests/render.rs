//! The renderer against the Python's pictures.

mod support;

use std::time::Instant;

use mapalicious::{Image, Map, Orientation, RenderOptions, TetraRect, render};
use support::{refs_dir, repo_root};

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
    mean: f64,
}

#[allow(clippy::cast_precision_loss, reason = "pixel counts are small")]
fn difference(got: &Map, want: &Picture) -> Difference {
    assert_eq!((got.width, got.height), (want.width, want.height));
    let (mut pixels, mut max, mut total) = (0, 0, 0_u64);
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
        total += u64::from(worst);
    }
    let mean = total as f64 / (got.width * got.height) as f64;
    Difference { pixels, max, mean }
}

fn draw(source: &Picture, quaternion: &serde_json::Value, options: &RenderOptions) -> Map {
    let image = Image::new(source.width, source.height, &source.data).unwrap();
    render(&image, &TetraRect::new(), orientation(quaternion), options).unwrap()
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
    let got = draw(&source, quaternion, &options);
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

/// The published map, at full size. Run it with
/// `cargo test --release -p mapalicious --features rayon --test render -- --ignored --nocapture`.
#[test]
#[ignore = "full size: needs refs/ and a release build"]
fn the_published_map_is_reproduced() {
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
    let start = Instant::now();
    let got = draw(&source, quaternion, &RenderOptions::default());
    let taken = start.elapsed();
    println!(
        "rendered in {taken:.2?}; peak {:?} MiB, {held:?} MiB before (reset: {reset})",
        peak_mib()
    );

    let found = difference(&got, &want);
    println!(
        "{} of {} pixels differ, by at most {}; mean {:.6}",
        found.pixels,
        got.width * got.height,
        found.max,
        found.mean
    );
    assert!(found.max <= 2 && found.mean <= 0.1, "{found:?}");
}
