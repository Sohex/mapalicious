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

fn holes(options: &RenderOptions, side: usize) -> Map {
    let data = pattern();
    let source = Image::new(64, 32, &data).unwrap();
    let turn = Orientation::new(0.9, 0.3, -0.2, 0.25).unwrap();
    render_in_tiles(&source, &Holes, turn, options, side).unwrap()
}

fn small(supersample: usize) -> RenderOptions {
    RenderOptions {
        width: 60,
        supersample: Some(supersample),
        ..RenderOptions::default()
    }
}

/// Away from the picture's border, where the Python leaves out the outline of
/// a map that only touches its box and runs the graticule to the edge.
#[test]
fn areas_with_no_map_match_the_python() {
    let want = include_bytes!("../../tests/data/holes.rgb");
    let (pictures, rest) = want.as_chunks::<{ 60 * 30 * 3 }>();
    assert_eq!((pictures.len(), rest.len()), (3, 0));
    for (s, want) in (1..).zip(pictures) {
        let got = holes(&small(s), 16);
        assert_eq!((got.width, got.height), (60, 30));
        let pairs = got.data.chunks(3).zip(want.chunks(3));
        let mut by_border = 0;
        for (i, (a, b)) in pairs.enumerate() {
            if a != b {
                let (col, row) = (i % 60, i / 60);
                let inside = (2..58).contains(&col) && (2..28).contains(&row);
                assert!(!inside, "supersample {s} at {col} {row}");
                by_border += 1;
            }
        }
        assert!(by_border > 0, "supersample {s}: the discs touch the border");
    }
}

#[test]
fn tile_size_does_not_matter() {
    for supersample in [1, 2, 3, 8] {
        for graticule in [Some(30.0), None] {
            let options = RenderOptions {
                graticule,
                ..small(supersample)
            };
            // One tile of the whole 60 x 30 map.
            let whole = holes(&options, 60);
            for side in [1, 2, 3, 7, 16, 29, 59, 1000] {
                assert_eq!(
                    holes(&options, side),
                    whole,
                    "tiles of {side}, supersample {supersample}"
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

/// A tile holds its own samples and `2 * supersample` more on each side,
/// within the picture, and no others.
#[test]
fn a_tile_computes_only_its_samples_and_their_margin() {
    let source = Image::new(1, 1, &[0; 3]).unwrap();
    // 60 x 30 pixels in tiles of 25: across 0..25, 25..50 and 50..60, down
    // 0..25 and 25..30.
    for (supersample, across, down) in [
        (1, 27 + 29 + 12, 27 + 7),
        (2, 54 + 58 + 24, 54 + 14),
        (3, 81 + 87 + 36, 81 + 21),
    ] {
        let counted = Counted(AtomicUsize::new(0));
        let options = small(supersample);
        render_in_tiles(&source, &counted, Orientation::IDENTITY, &options, 25).unwrap();
        // And one corner of the extent, which is off this map.
        assert_eq!(counted.0.into_inner(), across * down + 1);
    }
}

/// What a thread holds for its tile is a few MiB at most, so memory does not grow
/// much with threads, and not at all with the width of the map.
#[test]
fn a_tile_is_small_whatever_the_sampling() {
    let bytes_a_sample = size_of::<[f32; 3]>() + 2 * size_of::<f64>() + size_of::<u8>();
    for supersample in 1..=MAX_SUPERSAMPLE {
        let edge = tile_side(supersample) * supersample + 4 * supersample;
        let bytes = edge * edge * bytes_a_sample;
        assert!(bytes < 3 << 20, "{supersample}: {bytes} bytes");
        // And the margin, computed twice, is no more than the tile itself.
        let inner = tile_side(supersample) * supersample;
        assert!(edge * edge < 2 * inner * inner, "{supersample}: {edge}");
    }
}

/// The tiles `render` cuts are those of [`tile_side`].
#[test]
fn a_map_is_drawn_tile_by_tile() {
    let source = Image::new(1, 1, &[0; 3]).unwrap();
    let options = RenderOptions {
        width: 200,
        ..small(2)
    };
    // 200 x 100 pixels in tiles of 64: 0..64, 64..128, 128..192 and 192..200
    // across, 0..64 and 64..100 down, at 2 samples to a pixel and 4 of margin.
    let counted = Counted(AtomicUsize::new(0));
    render(&source, &counted, Orientation::IDENTITY, &options).unwrap();
    let (across, down) = (132 + 136 + 136 + 20, 132 + 76);
    // And one corner of the extent, which is off this map.
    assert_eq!(counted.0.into_inner(), across * down + 1);
}

#[test]
fn every_pixel_is_in_one_tile() {
    for (width, height, side) in [
        (1, 1, 1),
        (10, 7, 3),
        (9, 6, 3),
        (5, 5, 64),
        (65_536, 3, 16),
        (3, 65_536, 16),
    ] {
        let mut data = vec![0_u8; width * height * 3];
        for tile in &mut tiles(&mut data, width, 3, side) {
            assert!(tile.rows.len() <= side);
            for (j, row) in tile.rows.iter_mut().enumerate() {
                assert!(row.len() <= side * 3);
                for (i, byte) in row.iter_mut().enumerate() {
                    // Which pixel this is meant to be, counted round 251.
                    let at = (tile.top + j) * width * 3 + tile.left * 3 + i;
                    *byte += u8::try_from(at % 251).unwrap() + 1;
                }
            }
        }
        for (at, &byte) in data.iter().enumerate() {
            assert_eq!(usize::from(byte), at % 251 + 1, "{width} x {height}: {at}");
        }
    }
}

/// Filtering in place gives the map that filtering a copy does, and only that
/// changes the data.
#[test]
fn a_source_may_be_drawn_over() {
    let data: Vec<u8> = (0..1440 * 720 * 3_u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24).to_le_bytes()[0])
        .collect();
    let source = Image::new(1440, 720, &data).unwrap();
    let turn = Orientation::new(0.9, 0.3, -0.2, 0.25).unwrap();
    let map = TetraRect::new();
    // Read as it is, averaged along its rows, shrunk, and read as it is
    // because a number of samples was asked for.
    for (width, supersample, rows_filtered) in [
        (800, None, false),
        (200, None, true),
        (100, None, false),
        (200, Some(2), false),
    ] {
        let options = RenderOptions {
            width,
            supersample,
            ..RenderOptions::default()
        };
        let mut lent = data.clone();
        let got = render_overwriting((1440, 720), &mut lent, &map, turn, &options);
        assert_eq!(got, render(&source, &map, turn, &options), "{width}");
        assert_eq!(lent != data, rows_filtered, "{width}");
    }
}

#[test]
fn data_that_cannot_be_drawn_is_left_alone() {
    let mut data: Vec<u8> = (0..64 * 32 * 3_u32).map(|i| i.to_le_bytes()[0]).collect();
    let was = data.clone();
    let draw = |size, data: &mut [u8], width| {
        let options = RenderOptions {
            width,
            ..RenderOptions::default()
        };
        render_overwriting(
            size,
            data,
            &TetraRect::new(),
            Orientation::IDENTITY,
            &options,
        )
    };
    assert_eq!(
        draw((64, 31), &mut data, 8),
        Err(RenderError::ImageSize {
            width: 64,
            height: 31,
            bytes: was.len()
        })
    );
    assert_eq!(
        draw((64, 32), &mut data, 0),
        Err(RenderError::OutputSize {
            width: 0,
            height: 0
        })
    );
    assert_eq!(data, was);
}

#[cfg(feature = "rayon")]
#[test]
fn thread_count_does_not_matter() {
    let draw = |threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                // Tiles of one pixel, and a source that is filtered first.
                let data = pattern();
                let options = RenderOptions {
                    width: 16,
                    ..RenderOptions::default()
                };
                let mut lent = data.clone();
                let map = TetraRect::new();
                let turn = Orientation::IDENTITY;
                let filtered = render_overwriting((64, 32), &mut lent, &map, turn, &options);
                assert_ne!(lent, data);
                (holes(&small(2), 1), filtered.unwrap())
            })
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
            supersample: Some(1),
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
    // 0.45 * 100 + 0.55 * (196, 204, 214) = (152.8, 157.2, 162.7).
    let edge = [153, 157, 163];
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
        supersample: Some(1),
        ..RenderOptions::default()
    };
    let got = render(&source, &map, Orientation::IDENTITY, &options).unwrap();
    assert_eq!((got.width, got.height), (91, 91));
    let pixel = |lon: usize, lat: usize| {
        let (col, row) = (lon, lat);
        <[u8; 3]>::try_from(&got.data[(row * 91 + col) * 3..][..3]).unwrap()
    };
    // One degree to a sample, and 91 pixels wide, so lines are thinned by k:
    // half widths of 1.7 k = 0.513 for the halo, 0.65 k = 0.196 for a line and
    // 0.95 k = 0.287 for a heavy one. A sample d off a line is covered by
    // half width + 0.5 - d, and never by more than twice the half width.
    let k = 0.091_f64.sqrt();
    let covered = |half: f64, d: f64| (half * k + 0.5 - d).clamp(0.0, (2.0 * half * k).min(1.0));
    let under = |halo: f64, d: f64| {
        let a = covered(1.7, d) * 0.32;
        100.0 * (1.0 - a) + halo * a
    };
    let over = |colour: f64, a: f64| colour * (1.0 - a) + 255.0 * a;
    let on = |halo: f64| over(under(halo, 0.0), covered(0.65, 0.0) * 0.6);
    let beside = |halo: f64| under(halo, 1.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a colour, rounded as the render does"
    )]
    let bytes = |f: &dyn Fn(f64) -> f64| [6.0, 10.0, 16.0].map(|h| f(h).round_ties_even() as u8);
    // Column 15 is longitude -30; row 30 is away from every parallel.
    assert_eq!(pixel(15, 25), bytes(&on));
    assert_eq!(pixel(14, 25), bytes(&beside));
    assert_eq!(pixel(16, 25), bytes(&beside));
    // Two off, nothing reaches.
    assert_eq!(pixel(13, 25), [100; 3]);
    // Row 15 is latitude 30, row 75 latitude -30.
    assert_eq!(pixel(25, 15), bytes(&on));
    assert_eq!(pixel(25, 75), bytes(&on));
    assert_eq!(pixel(25, 45 + 5), [100; 3]);
    // The prime meridian and equator are heavier: white again at 0.8.
    let heavy = |halo: f64| over(on(halo), covered(0.95, 0.0) * 0.8);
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
        assert_eq!(*pixel, [201, 5, 255], "{i}");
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
            supersample: Some(1),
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
            supersample: Some(supersample),
            ..base.clone()
        };
        assert_eq!(check(square, &options), Ok(8));
    }
    for supersample in [0, 9] {
        let options = RenderOptions {
            supersample: Some(supersample),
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
            supersample: None,
            graticule: Some(30.0),
            outline: true,
            transparent: false,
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

/// Whether a pixel is the source's grey with nothing drawn over it.
fn plain(map: &Map, col: usize, row: usize) -> bool {
    map.data[(row * map.width + col) * 3..][..3] == [100; 3]
}

fn lines_over_grey(projection: &dyn Projection, width: usize, supersample: usize) -> Map {
    let source = Image::new(1, 1, &[100; 3]).unwrap();
    let options = RenderOptions {
        width,
        supersample: Some(supersample),
        outline: false,
        ..RenderOptions::default()
    };
    render(&source, projection, Orientation::IDENTITY, &options).unwrap()
}

#[test]
fn the_antimeridian_is_drawn() {
    // Column c is longitude 135 + c and row r latitude 45 - r: 180 is column 45.
    let map = Degrees::new(134.5, 225.5, -45.5, 45.5);
    for supersample in [1, 2, 3] {
        let got = lines_over_grey(&map, 91, supersample);
        for row in (2..89).filter(|row| (row + 15) % 30 > 4) {
            let red = |col: usize| got.data[(row * 91 + col) * 3];
            // Bare grey is 100, and the halo alone only darkens it.
            assert!(red(45) > 150, "row {row}: {}", red(45));
            // Heavier than the meridian at 150, column 15.
            assert!(red(45) > red(15));
            // And evenly to both sides.
            for off in 1..5 {
                assert_eq!(red(45 - off), red(45 + off), "row {row}, {off} off");
            }
        }
    }
}

/// Plate carree that jumps 60 degrees east at x = 0: a cut with map on both
/// sides of it.
struct Jump;

impl Projection for Jump {
    fn extent(&self) -> Extent {
        Degrees::new(-45.0, 45.0, -20.0, 20.0).0
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let lon = if x < 0.0 { x - 15.0 } else { x + 45.0 };
        Some(vector_from_lonlat(lon, y + 0.001))
    }
}

/// Nothing follows the jump, at any size, and the lines either side stay.
#[test]
fn a_cut_is_not_drawn_across_at_any_size() {
    for width in [30, 90, 900] {
        for supersample in [1, 2] {
            let got = lines_over_grey(&Jump, width, supersample);
            let height = got.height;
            // A row between parallels: y = 10, latitude 10.
            let row = height / 4;
            // The meridians 15 degrees from the cut are clear of it: -30 is at
            // x = -15, and 60 at x = 15.
            let column = |x: f64| {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss,
                    reason = "a column of a small map"
                )]
                let col = ((x + 45.0) / 90.0 * width as f64) as usize;
                col
            };
            assert!(!plain(&got, column(-15.0), row), "{width}");
            assert!(!plain(&got, column(15.0), row), "{width}");
            // Drawing across the jump, from -15 to 45, would mark the pixels
            // beside it, as the meridians 0 and 30 are inside it.
            let middle = width / 2;
            for col in [middle - 1, middle] {
                assert!(plain(&got, col, row), "{width} x {supersample}: {col}");
            }
        }
    }
}

/// Azimuthal equidistant about the north pole: the radius is the distance from
/// the pole in degrees, and longitude 0 points down.
struct Polar;

impl Projection for Polar {
    fn extent(&self) -> Extent {
        Degrees::new(-20.5, 20.5, -20.5, 20.5).0
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        Some(vector_from_lonlat(
            x.atan2(-y).to_degrees(),
            90.0 - x.hypot(y),
        ))
    }
}

#[test]
fn meridians_reach_the_pole() {
    // Wide enough for full lines, at 25 pixels to a degree, with the pole on
    // the centre of pixel (512, 512). The meridians 0, 90, 180 and -90 are the
    // row and column through it.
    let got = lines_over_grey(&Polar, 1025, 2);
    for r in 0..=450 {
        for (col, row) in [
            (512, 512 + r),
            (512, 512 - r),
            (512 + r, 512),
            (512 - r, 512),
        ] {
            assert!(got.data[(row * 1025 + col) * 3] > 150, "{col}, {row}");
        }
    }
    // Between meridians 0 and 30, 12 degrees out, the picture is bare.
    assert!(plain(&got, 512 + 75, 512 + 275));
}

#[test]
fn colours_are_rounded_halves_to_even() {
    // The left half of the one pixel has a map and the right half none, so the
    // pixel is half the source and half the background, red 13.
    struct Half;
    impl Projection for Half {
        fn extent(&self) -> Extent {
            Degrees::new(0.0, 1.0, 0.0, 1.0).0
        }
        fn inverse(&self, x: f64, _: f64) -> Option<[f64; 3]> {
            (x < 0.5).then_some([0.0, 0.0, 1.0])
        }
    }
    let options = RenderOptions {
        width: 1,
        supersample: Some(2),
        graticule: None,
        outline: false,
        transparent: false,
    };
    // 56.5 goes down to 56, 57.5 up to 58, and 57 stays.
    for (grey, want) in [(100, 56), (101, 57), (102, 58)] {
        let data = [grey; 3];
        let source = Image::new(1, 1, &data).unwrap();
        let got = render(&source, &Half, Orientation::IDENTITY, &options).unwrap();
        assert_eq!(got.data[0], want, "{grey}");
    }
}

/// Half an output pixel, and never under a sample: 1, 1, 2, 2, 3, 3, 4 and 4
/// samples.
#[test]
fn the_outline_keeps_its_width() {
    // Nothing is left of x = 0.
    struct Right;
    impl Projection for Right {
        fn extent(&self) -> Extent {
            Degrees::new(-4.0, 4.0, 0.0, 8.0).0
        }
        fn inverse(&self, x: f64, _: f64) -> Option<[f64; 3]> {
            (x >= 0.0).then_some([0.0, 0.0, 1.0])
        }
    }
    let source = Image::new(1, 1, &[100; 3]).unwrap();
    for supersample in 1..=8_u32 {
        let options = RenderOptions {
            width: 8,
            supersample: Some(supersample as usize),
            graticule: None,
            outline: true,
            transparent: false,
        };
        let got = render(&source, &Right, Orientation::IDENTITY, &options).unwrap();
        let share = f64::from(supersample.div_ceil(2)) / f64::from(supersample);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a colour"
        )]
        let want = (100.0 + (152.8 - 100.0) * share).round_ties_even() as u8;
        assert_eq!(got.data[(3 * 8 + 4) * 3], want, "{supersample}");
        assert!(plain(&got, 5, 3), "{supersample}");
    }
}

/// Automatic sampling of a tetrahedral map, turned so that the poles and the
/// antimeridian are all inside it, with nothing drawn over it.
fn small_tetra(data: &[u8], width: usize, supersample: Option<usize>) -> Map {
    let source = Image::new(1440, 720, data).unwrap();
    let options = RenderOptions {
        width,
        supersample,
        graticule: None,
        outline: false,
        transparent: false,
    };
    let turn = Orientation::new(0.9, 0.3, -0.2, 0.25).unwrap();
    render(&source, &TetraRect::new(), turn, &options).unwrap()
}

/// The furthest any pixel is from `want`.
fn furthest(map: &Map, want: u8) -> u8 {
    map.data.iter().map(|v| v.abs_diff(want)).max().unwrap()
}

#[test]
fn detail_finer_than_a_pixel_averages_to_its_mean() {
    // One source pixel on, the next off, in squares and in columns. The columns
    // are the harder near the poles, where a map pixel spans many of them.
    for (squares, limit) in [(true, 12), (false, 31)] {
        let data: Vec<u8> = (0..720)
            .flat_map(|row| (0..1440).map(move |col| (col + if squares { row } else { 0 }) % 2))
            .flat_map(|on: usize| [if on == 0 { 0 } else { 200 }; 3])
            .collect();
        // 10.7 source pixels to a map pixel, which averages the source down by
        // two, so the pattern goes exactly.
        assert_eq!(furthest(&small_tetra(&data, 100, None), 100), 0);
        // 5.4: more samples only, so nearly.
        let auto = furthest(&small_tetra(&data, 200, None), 100);
        let two = furthest(&small_tetra(&data, 200, Some(2)), 100);
        assert!(auto <= limit && two >= 70, "{squares}: {auto} and {two}");
    }
}

#[test]
fn a_smooth_picture_is_kept_across_the_poles_and_antimeridian() {
    // Each channel is a component of the unit vector, so smooth on the globe.
    let colour = |v: [f64; 3]| v.map(|c| 127.5 + 100.0 * c);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a colour"
    )]
    let data: Vec<u8> = (0..720_u32)
        .flat_map(|row| (0..1440_u32).map(move |col| (col, row)))
        .flat_map(|(col, row)| {
            let lon = (f64::from(col) + 0.5) / 4.0 - 180.0;
            let lat = 90.0 - (f64::from(row) + 0.5) / 4.0;
            colour(vector_from_lonlat(lon, lat)).map(|c| c.round() as u8)
        })
        .collect();
    let (map, turn) = (
        TetraRect::new(),
        Orientation::new(0.9, 0.3, -0.2, 0.25).unwrap(),
    );
    for width in [100, 200] {
        let got = small_tetra(&data, width, None);
        let e = map.extent();
        let mut worst: f64 = 0.0;
        for (i, pixel) in got.data.as_chunks::<3>().0.iter().enumerate() {
            let at = |cell: usize, cells: usize| {
                (f64::from(u32::try_from(cell).unwrap()) + 0.5)
                    / f64::from(u32::try_from(cells).unwrap())
            };
            let x = e.x_min + at(i % width, width) * (e.x_max - e.x_min);
            let y = e.y_max - at(i / width, got.height) * (e.y_max - e.y_min);
            let want = colour(turn.rotate(map.inverse(x, y).unwrap()));
            for (got, want) in pixel.iter().zip(want) {
                worst = worst.max((f64::from(*got) - want).abs());
            }
        }
        // A level of rounding, and a little for the curve under a pixel.
        assert!(worst < 1.1, "{width}: {worst}");
    }
}

#[test]
fn the_size_is_known_without_drawing() {
    let options = RenderOptions {
        width: 4000,
        ..RenderOptions::default()
    };
    // 4000 / sqrt(3) is 2309.4.
    assert_eq!(
        map_size(&crate::TetraRect::new(), &options),
        Ok((4000, 2309))
    );
    let options = RenderOptions {
        supersample: Some(9),
        ..options
    };
    assert_eq!(
        map_size(&crate::TetraRect::new(), &options),
        Err(RenderError::Supersample(9))
    );
}

/// What is off the map is left clear, and a pixel partly on it is as solid as
/// the share of its samples that are, in the colour of those.
#[test]
fn a_transparent_map_is_clear_where_there_is_no_map() {
    for supersample in [1, 2, 3] {
        let solid = holes(&small(supersample), 16);
        let options = RenderOptions {
            transparent: true,
            ..small(supersample)
        };
        let clear = holes(&options, 16);
        assert_eq!((solid.channels, clear.channels), (3, 4));
        assert_eq!(clear.data.len(), 60 * 30 * 4);
        assert_eq!(holes(&options, 7), clear, "supersample {supersample}");
        let mut partly = 0;
        for (got, over) in clear.data.chunks(4).zip(solid.data.chunks(3)) {
            let alpha = f64::from(got[3]) / 255.0;
            // Laid on the background, it is the map drawn without
            // transparency, to the rounding of the two.
            for k in 0..3 {
                let shown = f64::from(got[k]) * alpha + f64::from(BACKGROUND[k]) * (1.0 - alpha);
                assert!(
                    (shown - f64::from(over[k])).abs() <= 1.5,
                    "{got:?} {over:?}"
                );
            }
            // Alpha takes the levels of whole samples.
            let count = u32::try_from(supersample * supersample).unwrap();
            let samples = alpha * f64::from(count);
            assert!((samples - samples.round()).abs() < 0.02, "{alpha}");
            if got[3] == 0 {
                assert_eq!(got, [0; 4]);
            }
            partly += usize::from(got[3] > 0 && got[3] < 255);
        }
        assert_eq!(partly > 20, supersample > 1, "{partly}");
    }
}

/// A disc that just touches the four sides of its picture, all one place.
struct Disc;

impl Projection for Disc {
    fn extent(&self) -> Extent {
        Extent {
            x_min: -1.0,
            x_max: 1.0,
            y_min: -1.0,
            y_max: 1.0,
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        (x.hypot(y) <= 1.0).then(|| vector_from_lonlat(15.0, 15.0))
    }
}

/// Where a map only touches the picture's border it is outlined there as
/// everywhere else, whereas one that fills the picture never is.
#[test]
fn a_map_touching_the_border_is_outlined_there() {
    let data = [100; 6];
    let source = Image::new(2, 1, &data).unwrap();
    let options = RenderOptions {
        width: 41,
        supersample: Some(1),
        graticule: None,
        ..RenderOptions::default()
    };
    let map = render(&source, &Disc, Orientation::IDENTITY, &options).unwrap();
    let at = |map: &Map, col: usize, row: usize| map.data[(row * 41 + col) * 3];
    let edge = at(&map, 20, 0);
    assert_ne!(edge, 100, "the top of the disc");
    for (col, row) in [(0, 20), (40, 20), (20, 40)] {
        assert_eq!(at(&map, col, row), edge, "{col} {row}");
    }
    assert_eq!(at(&map, 20, 1), 100);
    assert_eq!(at(&map, 1, 20), 100);
    assert_eq!(at(&map, 20, 39), 100);
    assert_eq!(at(&map, 39, 20), 100);

    let full = Degrees::new(-10.0, 10.0, -10.0, 10.0);
    let map = render(&source, &full, Orientation::IDENTITY, &options).unwrap();
    assert!(map.data.iter().all(|&v| v == 100));
}

/// A map fills its box only if it reaches all four corners.
#[test]
fn one_missing_corner_is_enough() {
    struct Cut(f64, f64);
    impl Projection for Cut {
        fn extent(&self) -> Extent {
            Disc.extent()
        }
        fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
            (x * self.0 + y * self.1 < 1.9).then_some([0.0, 0.0, 1.0])
        }
    }
    for (a, b) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
        assert!(!fills(&Cut(a, b)), "{a} {b}");
    }
    assert!(fills(&Cut(0.0, 0.0)));
}
