use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::{TetraRect, vector_from_lonlat};

/// Two orthographic hemispheres, the second smaller and with a hole, so that
/// there are areas with no map. Repeated in `tests/data/make_holes.py`.
struct Holes;

impl Projection for Holes {
    fn extent(&self) -> Extent {
        Extent {
            x_min: 0.0,
            x_max: 4.0,
            y_min: 0.0,
            y_max: 2.0,
        }
    }

    #[allow(clippy::many_single_char_names, reason = "coordinates")]
    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let (u, v) = (x - 1.0, y - 1.0);
        if u * u + v * v <= 1.0 {
            return Some([u, v, (1.0 - (u * u + v * v)).sqrt()]);
        }
        let (s, t) = ((x - 3.0) / 0.8, (y - 1.0) / 0.8);
        let r2 = s * s + t * t;
        (0.09..=1.0)
            .contains(&r2)
            .then(|| [-s, t, -(1.0 - r2).sqrt()])
    }
}

/// Plate carree over a given extent, in degrees.
struct Degrees(Extent);

impl Degrees {
    fn new(x_min: f64, x_max: f64, y_min: f64, y_max: f64) -> Self {
        Self(Extent {
            x_min,
            x_max,
            y_min,
            y_max,
        })
    }
}

impl Projection for Degrees {
    fn extent(&self) -> Extent {
        self.0
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        Some(vector_from_lonlat(x, y))
    }
}

/// The 64 x 32 source of `tests/data/make_holes.py`.
fn pattern() -> Vec<u8> {
    (0..32_u32)
        .flat_map(|r| {
            (0..64_u32).flat_map(move |c| {
                [c * 37 + r * 11, c * 5 + r * 53, c * c + r * 7].map(|v| v.to_le_bytes()[0])
            })
        })
        .collect()
}

fn holes(options: &RenderOptions, band_rows: usize) -> Map {
    let data = pattern();
    let source = Image::new(64, 32, &data).unwrap();
    let turn = Orientation::new(0.9, 0.3, -0.2, 0.25).unwrap();
    render_in_bands(&source, &Holes, turn, options, band_rows).unwrap()
}

fn small(supersample: usize) -> RenderOptions {
    RenderOptions {
        width: 60,
        supersample,
        ..RenderOptions::default()
    }
}

#[test]
fn areas_with_no_map_match_the_python() {
    let want = include_bytes!("../../tests/data/holes.rgb");
    let (pictures, rest) = want.as_chunks::<{ 60 * 30 * 3 }>();
    assert_eq!((pictures.len(), rest.len()), (3, 0));
    for (s, want) in (1..).zip(pictures) {
        let got = holes(&small(s), BAND_ROWS);
        assert_eq!((got.width, got.height), (60, 30));
        let differing = got
            .data
            .iter()
            .zip(want.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(differing, 0, "supersample {s}");
    }
}

#[test]
fn band_size_does_not_matter() {
    for supersample in [1, 2, 3, 8] {
        for graticule in [Some(30.0), None] {
            let options = RenderOptions {
                graticule,
                ..small(supersample)
            };
            let whole = holes(&options, 30);
            for band_rows in [1, 2, 3, 7, 16, 29, 1000] {
                assert_eq!(
                    holes(&options, band_rows),
                    whole,
                    "bands of {band_rows}, supersample {supersample}"
                );
            }
        }
    }
}

/// Counts the samples asked of a projection.
struct Counted(AtomicUsize);

impl Projection for Counted {
    fn extent(&self) -> Extent {
        Holes.extent()
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Holes.inverse(x, y)
    }
}

/// A band holds its own sample rows and `2 * supersample` more at each end,
/// within the picture, and no others.
#[test]
fn a_band_computes_only_its_rows_and_their_margin() {
    let source = Image::new(1, 1, &[0; 3]).unwrap();
    // 30 output rows in bands of 7: 0..7, 7..14, 14..21, 21..28 and 28..30.
    for (supersample, sample_rows) in [
        (1, 9 + 11 + 11 + 11 + 4),
        (2, 18 + 22 + 22 + 22 + 8),
        (3, 27 + 33 + 33 + 33 + 12),
    ] {
        let counted = Counted(AtomicUsize::new(0));
        let options = small(supersample);
        render_in_bands(&source, &counted, Orientation::IDENTITY, &options, 7).unwrap();
        assert_eq!(counted.0.into_inner(), sample_rows * 60 * supersample);
    }
}

#[cfg(feature = "rayon")]
#[test]
fn thread_count_does_not_matter() {
    let draw = |threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| holes(&small(2), 1))
    };
    let one = draw(1);
    for threads in [2, 7] {
        assert_eq!(draw(threads), one, "{threads} threads");
    }
}

#[test]
fn without_an_outline_the_edge_keeps_its_colour() {
    let grey = [100; 3];
    let source = Image::new(1, 1, &grey).unwrap();
    let draw = |outline| {
        let options = RenderOptions {
            supersample: 1,
            graticule: None,
            outline,
            ..small(1)
        };
        render(&source, &Holes, Orientation::IDENTITY, &options).unwrap()
    };
    let (with, without) = (draw(true), draw(false));
    let count = |map: &Map, colour| {
        map.data
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|&&pixel| pixel == colour)
            .count()
    };
    let background = [13, 16, 21];
    // 0.45 * 100 + 0.55 * (196, 204, 214), truncated.
    let edge = [152, 157, 162];
    assert_eq!(count(&without, edge), 0);
    assert!(count(&with, edge) > 100);
    assert_eq!(
        count(&with, edge) + count(&with, grey),
        count(&without, grey)
    );
    assert_eq!(count(&with, background), count(&without, background));
    assert_eq!(count(&without, grey) + count(&without, background), 60 * 30);
    // The top left corner is off both discs, the left disc's middle on it.
    assert_eq!(with.data[..3], background);
    assert_eq!(with.data[(15 * 60 + 15) * 3..][..3], grey);
}

#[test]
fn graticule_lines_are_where_a_closed_form_puts_them() {
    // Half a degree off whole degrees, so pixel centres are on whole ones:
    // column c is longitude c - 45 and row r latitude 45 - r.
    let map = Degrees::new(-45.5, 45.5, -45.5, 45.5);
    let source = Image::new(1, 1, &[100; 3]).unwrap();
    let options = RenderOptions {
        width: 91,
        supersample: 1,
        ..RenderOptions::default()
    };
    let got = render(&source, &map, Orientation::IDENTITY, &options).unwrap();
    assert_eq!((got.width, got.height), (91, 91));
    let pixel = |lon: usize, lat: usize| {
        let (col, row) = (lon, lat);
        <[u8; 3]>::try_from(&got.data[(row * 91 + col) * 3..][..3]).unwrap()
    };
    // One degree to a sample. A sample on a line has the halo (coverage 1) and
    // the white line (1, as 0.65 + 0.5 > 1): (100 * 0.68 + halo * 0.32) * 0.4
    // + 255 * 0.6. One off it, the halo still covers 1 and the white line 0.15.
    let on = |halo: f64| (100.0 * 0.68 + halo * 0.32) * 0.4 + 255.0 * 0.6;
    let beside = |halo: f64| (100.0 * 0.68 + halo * 0.32) * (1.0 - 0.09) + 255.0 * 0.09;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a colour, truncated as the render does"
    )]
    let bytes = |f: &dyn Fn(f64) -> f64| [6.0, 10.0, 16.0].map(|h| f(h) as u8);
    // Column 15 is longitude -30; row 30 is away from every parallel.
    assert_eq!(pixel(15, 25), bytes(&on));
    assert_eq!(pixel(14, 25), bytes(&beside));
    assert_eq!(pixel(16, 25), bytes(&beside));
    // Two off, only the halo reaches, by 0.2; three off, nothing.
    assert_eq!(pixel(13, 25), bytes(&|h| 100.0 * (1.0 - 0.064) + h * 0.064));
    assert_eq!(pixel(12, 25), [100; 3]);
    // Row 15 is latitude 30, row 75 latitude -30.
    assert_eq!(pixel(25, 15), bytes(&on));
    assert_eq!(pixel(25, 75), bytes(&on));
    assert_eq!(pixel(25, 45 + 5), [100; 3]);
    // The prime meridian and equator are heavier: white again at 0.8.
    let heavy = |halo: f64| on(halo) * 0.2 + 255.0 * 0.8;
    assert_eq!(pixel(45, 25), bytes(&heavy));
    assert_eq!(pixel(25, 45), bytes(&heavy));
}

#[test]
fn a_constant_source_gives_a_constant_map() {
    let data: Vec<u8> = [201, 5, 255].repeat(12);
    let source = Image::new(4, 3, &data).unwrap();
    let options = RenderOptions {
        width: 50,
        graticule: None,
        ..RenderOptions::default()
    };
    let turn = Orientation::new(0.3, -0.5, 0.7, 0.2).unwrap();
    let got = render(&source, &TetraRect::new(), turn, &options).unwrap();
    // 50 / sqrt(3) = 28.9.
    assert_eq!((got.width, got.height), (50, 29));
    for (i, pixel) in got.data.as_chunks::<3>().0.iter().enumerate() {
        // Interpolating equal values can fall a rounding short of a whole one.
        for (got, want) in pixel.iter().zip([201, 5, 255]) {
            assert!(want - got <= u8::from(*got != want), "{i}: {pixel:?}");
        }
    }
}

#[test]
fn moving_the_picture_east_and_turning_the_world_with_it_changes_nothing() {
    let data = pattern();
    // A quarter turn: 16 of the 64 columns.
    let shifted: Vec<u8> = data
        .as_chunks::<{ 64 * 3 }>()
        .0
        .iter()
        .flat_map(|row| {
            let mut row = row.to_vec();
            row.rotate_right(16 * 3);
            row
        })
        .collect();
    let turn = Orientation::new(0.9, 0.3, -0.2, 0.25).unwrap();
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let quarter = Orientation::new(half, 0.0, half, 0.0).unwrap();
    let options = RenderOptions {
        width: 120,
        graticule: None,
        ..RenderOptions::default()
    };
    let map = TetraRect::new();
    let draw = |data: &[u8], orientation| {
        let source = Image::new(64, 32, data).unwrap();
        render(&source, &map, orientation, &options).unwrap()
    };
    let (before, after) = (draw(&data, turn), draw(&shifted, turn.then(quarter)));
    let worst = before
        .data
        .iter()
        .zip(&after.data)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(worst <= 1, "{worst}");
}

#[test]
fn the_height_follows_the_extent_rounding_halves_to_even() {
    let source = Image::new(1, 1, &[0; 3]).unwrap();
    for (width, height) in [(5, 2), (7, 4), (6, 3)] {
        let options = RenderOptions {
            width,
            supersample: 1,
            ..RenderOptions::default()
        };
        let map = Degrees::new(10.0, 14.0, 20.0, 22.0);
        let got = render(&source, &map, Orientation::IDENTITY, &options).unwrap();
        assert_eq!((got.width, got.height), (width, height));
        assert_eq!(got.data.len(), width * height * 3);
    }
}

#[test]
fn bad_options_are_refused() {
    let base = RenderOptions {
        width: 8,
        ..RenderOptions::default()
    };
    let square = Degrees::new(0.0, 1.0, 0.0, 1.0).0;
    let check = |extent, options: &RenderOptions| output_height(extent, options);

    assert_eq!(check(square, &base), Ok(8));
    for supersample in [1, 8] {
        let options = RenderOptions {
            supersample,
            ..base.clone()
        };
        assert_eq!(check(square, &options), Ok(8));
    }
    for supersample in [0, 9] {
        let options = RenderOptions {
            supersample,
            ..base.clone()
        };
        assert_eq!(
            check(square, &options),
            Err(RenderError::Supersample(supersample))
        );
    }
    for spacing in [0.0, -30.0, f64::INFINITY, f64::NAN] {
        let options = RenderOptions {
            graticule: Some(spacing),
            ..base.clone()
        };
        let got = check(square, &options);
        assert!(
            matches!(got, Err(RenderError::Graticule(s)) if s.to_bits() == spacing.to_bits()),
            "{spacing}: {got:?}"
        );
    }
    for (x_max, y_max) in [
        (0.0, 1.0),
        (1.0, 0.0),
        (-1.0, 1.0),
        (1.0, -1.0),
        (f64::INFINITY, 1.0),
        (1.0, f64::INFINITY),
        (f64::NAN, 1.0),
        (1.0, f64::NAN),
    ] {
        let extent = Degrees::new(0.0, x_max, 0.0, y_max).0;
        let got = check(extent, &base);
        assert!(matches!(got, Err(RenderError::Extent(_))), "{got:?}");
    }
}

#[test]
fn absurd_outputs_are_refused() {
    let sized = |width, tall: f64| {
        let options = RenderOptions {
            width,
            ..RenderOptions::default()
        };
        output_height(Degrees::new(0.0, 1.0, 0.0, tall).0, &options)
    };
    let refused = |width, height| Err(RenderError::OutputSize { width, height });
    assert_eq!(sized(0, 1.0), refused(0, 0));
    assert_eq!(sized(1, 0.25), refused(1, 0));
    assert_eq!(sized(65536, 1.0 / 65536.0), Ok(1));
    assert_eq!(sized(65537, 1.0 / 65537.0), refused(65537, 1));
    assert_eq!(sized(1, 65536.0), Ok(65536));
    assert_eq!(sized(1, 65537.0), refused(1, 65537));
    // 2^28 pixels exactly, and one row more.
    assert_eq!(sized(16384, 1.0), Ok(16384));
    assert_eq!(sized(16384, 16385.0 / 16384.0), refused(16384, 16385));
    assert_eq!(sized(usize::MAX, 1.0), refused(usize::MAX, usize::MAX));
}

#[test]
fn render_passes_the_refusal_on() {
    let source = Image::new(1, 1, &[0; 3]).unwrap();
    let options = RenderOptions {
        width: 0,
        ..RenderOptions::default()
    };
    let got = render(&source, &Holes, Orientation::IDENTITY, &options);
    assert_eq!(
        got,
        Err(RenderError::OutputSize {
            width: 0,
            height: 0
        })
    );
}

#[test]
fn the_defaults_are_the_published_map_s() {
    assert_eq!(
        RenderOptions::default(),
        RenderOptions {
            width: 4000,
            supersample: 2,
            graticule: Some(30.0),
            outline: true,
        }
    );
}

#[test]
fn errors_say_what_was_wrong() {
    let extent = Degrees::new(1.0, 2.0, 3.0, 4.0).0;
    for (error, words) in [
        (
            RenderError::ImageSize {
                width: 3,
                height: 5,
                bytes: 7,
            },
            &["3 x 5", "7 bytes"][..],
        ),
        (RenderError::Extent(extent), &["x 1 to 2", "y 3 to 4"]),
        (RenderError::Supersample(11), &["1 to 8", "not 11"]),
        (RenderError::Graticule(-2.0), &["graticule", "-2"]),
        (
            RenderError::OutputSize {
                width: 9,
                height: 0,
            },
            &["9 x 0", "65536", "268435456"],
        ),
    ] {
        let said = error.to_string();
        for word in words {
            assert!(said.contains(word), "{said:?} lacks {word:?}");
        }
    }
}
