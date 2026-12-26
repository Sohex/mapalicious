use std::f64::consts::{FRAC_PI_4, PI, TAU};
use std::sync::Mutex;

use super::*;
use crate::{Extent, vector_from_lonlat};

/// The whole globe in Lambert's equal-area cylinder: every pixel of it covers
/// the same solid angle.
struct EqualArea;

impl Projection for EqualArea {
    fn extent(&self) -> Extent {
        Extent {
            x_min: -PI,
            x_max: PI,
            y_min: -1.0,
            y_max: 1.0,
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        (x.abs() <= PI && y.abs() <= 1.0).then(|| {
            let around = (1.0 - y * y).sqrt();
            [around * x.sin(), y, around * x.cos()]
        })
    }
}

/// Plate carree of the whole globe.
struct Carree;

impl Projection for Carree {
    fn extent(&self) -> Extent {
        Extent {
            x_min: -180.0,
            x_max: 180.0,
            y_min: -90.0,
            y_max: 90.0,
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        (x.abs() <= 180.0 && y.abs() <= 90.0).then(|| vector_from_lonlat(x, y))
    }
}

#[track_caller]
fn close(got: f64, want: f64, tolerance: f64) {
    assert!((got - want).abs() <= tolerance, "{got} != {want}");
}

#[test]
fn a_pixel_covers_its_share_of_the_globe() {
    // 4 pi over 400 x 100 pixels, and the side of that square.
    let want = (4.0 * PI / 40_000.0_f64).sqrt();
    close(pixel_arc(&EqualArea, 400, 100), want, want * 2e-3);
    // A plate carree pixel covers cos(lat) of a square of side 2 pi / 400. Half
    // the probes are above and half below the cosine of 45 degrees.
    let want = TAU / 400.0 * FRAC_PI_4.cos().sqrt();
    close(pixel_arc(&Carree, 400, 200), want, want * 2e-2);
}

#[test]
fn a_pixel_s_area_is_the_same_however_the_globe_is_turned() {
    // A flat patch spanned by two perpendicular unit vectors that have no zero
    // component, so a pixel's area is its area in the plane.
    struct Slanted;
    impl Projection for Slanted {
        fn extent(&self) -> Extent {
            EqualArea.extent()
        }
        fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
            let (u, v) = ([1.0, 2.0, 2.0], [2.0, 1.0, -2.0]);
            Some(std::array::from_fn(|k| (x * u[k] + y * v[k]) / 3.0))
        }
    }
    let want = (TAU / 400.0 * 2.0 / 100.0).sqrt();
    close(pixel_arc(&Slanted, 400, 100), want, 1e-12);
}

#[test]
fn a_map_with_nothing_on_it_has_no_scale() {
    struct Empty;
    impl Projection for Empty {
        fn extent(&self) -> Extent {
            EqualArea.extent()
        }
        fn inverse(&self, _: f64, _: f64) -> Option<[f64; 3]> {
            None
        }
    }
    close(pixel_arc(&Empty, 10, 10), 0.0, 0.0);
    let source = Image::new(2, 1, &[0; 6]).unwrap();
    let (supersample, averaged) = choose(&source, &Empty, 10, 10);
    assert_eq!((supersample, averaged.is_some()), (2, false));
}

/// The probes are the centres of a 64 x 64 grid over the extent, each with the
/// points a pixel to its right and below it.
#[test]
fn the_probes_cover_the_map_evenly() {
    struct Recorder(Mutex<Vec<(f64, f64)>>);
    impl Projection for Recorder {
        fn extent(&self) -> Extent {
            Extent {
                x_min: 10.0,
                x_max: 74.0,
                y_min: -20.0,
                y_max: 108.0,
            }
        }
        fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
            self.0.lock().unwrap().push((x, y));
            None
        }
    }
    let recorder = Recorder(Mutex::new(Vec::new()));
    pixel_arc(&recorder, 128, 32);
    let mut want = Vec::new();
    for row in 0..64 {
        for col in 0..64 {
            let (x, y) = (10.5 + f64::from(col), 107.0 - 2.0 * f64::from(row));
            want.extend([(x, y), (x + 0.5, y), (x, y - 4.0)]);
        }
    }
    assert_eq!(recorder.0.into_inner().unwrap(), want);
}

/// A source `footprint` times finer than a 400 x 100 equal-area map, and what is
/// chosen for it.
fn chosen(footprint: f64) -> (usize, Option<(usize, usize)>) {
    // Pixels of the source are arcs of pi / rows.
    let arc = pixel_arc(&EqualArea, 400, 100);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a source height"
    )]
    let rows = (PI * footprint / arc).round() as usize;
    let data = vec![0; rows * 2 * rows * 3];
    let source = Image::new(2 * rows, rows, &data).unwrap();
    let (supersample, averaged) = choose(&source, &EqualArea, 400, 100);
    (supersample, averaged.map(|a| (a.width, a.height)))
}

#[test]
fn a_source_up_to_twice_as_fine_is_left_alone() {
    for footprint in [0.3, 1.0, 1.99] {
        assert_eq!(chosen(footprint), (2, None), "{footprint}");
    }
}

#[test]
fn a_finer_source_gets_more_samples_and_then_is_averaged_down() {
    // A footprint of 100 / arc / pi rows: about 56.4 pixels to 1.
    let rows = |footprint: f64| {
        let exact = PI * footprint / pixel_arc(&EqualArea, 400, 100);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a source height"
        )]
        let rows = exact.round() as usize;
        rows
    };
    for (footprint, supersample, shrink) in [
        (2.2, 3, 1),
        (3.9, 4, 1),
        (7.9, 8, 1),
        (8.2, 5, 2),
        (15.8, 8, 2),
        (16.5, 6, 3),
        (30.0, 8, 4),
    ] {
        let tall = rows(footprint);
        let size = ((2 * tall).div_ceil(shrink), tall.div_ceil(shrink));
        assert_eq!(chosen(footprint), (supersample, Some(size)), "{footprint}");
    }
}

#[test]
fn the_finer_side_of_a_pixel_counts() {
    // 4000 columns of 0.09 degrees in rows of 18: the columns set the footprint.
    let data = vec![0; 4000 * 10 * 3];
    let source = Image::new(4000, 10, &data).unwrap();
    assert!(choose(&source, &EqualArea, 400, 100).1.is_some());
    let source = Image::new(10, 2000, &data[..10 * 2000 * 3]).unwrap();
    assert!(choose(&source, &EqualArea, 400, 100).1.is_some());
}

/// A grey picture from its rows.
fn grey(rows: &[&[u8]]) -> Vec<u8> {
    rows.iter()
        .flat_map(|row| row.iter().flat_map(|&v| [v; 3]))
        .collect()
}

fn averaged(rows: &[&[u8]], size: (usize, usize), apart: f64) -> Vec<u8> {
    let data = grey(rows);
    let source = Image::new(rows[0].len(), rows.len(), &data).unwrap();
    let got = average(&source, size, apart);
    assert_eq!((got.width, got.height), size);
    assert_eq!(got.data.len(), size.0 * size.1 * 3);
    got.data.chunks(3).map(|p| p[1]).collect()
}

#[test]
fn whole_blocks_are_averaged() {
    let rows: [&[u8]; 4] = [
        &[10, 20, 30, 40],
        &[50, 60, 70, 80],
        &[0, 0, 200, 200],
        &[0, 100, 200, 240],
    ];
    assert_eq!(averaged(&rows, (2, 2), 0.0), [35, 55, 25, 210]);
}

#[test]
fn part_pixels_count_by_their_part() {
    // Three columns into two: each new one is a whole old one and half the
    // middle, (2 a + b) / 3.
    assert_eq!(averaged(&[&[30, 90, 210]], (2, 1), 0.0), [50, 170]);
    let rows: [&[u8]; 3] = [&[30], &[90], &[210]];
    assert_eq!(averaged(&rows, (1, 2), 0.0), [50, 170]);
}

#[test]
fn colours_stay_apart() {
    let data = [10, 20, 30, 30, 60, 90];
    let source = Image::new(2, 1, &data).unwrap();
    assert_eq!(average(&source, (1, 1), 0.0).data, [20, 40, 60]);
}

#[test]
fn a_row_is_averaged_along_the_arc_the_samples_are_apart() {
    let row: &[u8] = &[0, 0, 0, 90, 0, 0, 0, 180];
    // One row is the equator, where 3 of 8 pixels are 3 / 8 of a turn. The mean
    // of three about each pixel, round the ends.
    let want = [60, 0, 30, 30, 30, 0, 60, 60];
    assert_eq!(averaged(&[row], (8, 1), 3.0 * TAU / 8.0), want);
    // Under a pixel apart, the row is left as it is.
    assert_eq!(averaged(&[row], (8, 1), TAU / 16.0), row);
    // Once round or more, every pixel has the row's mean.
    for apart in [TAU, 100.0] {
        assert_eq!(averaged(&[row], (8, 1), apart), [34; 8]);
    }
}

#[test]
fn rows_near_the_poles_are_averaged_further() {
    // Rows centred on 60, 0 and -60 degrees: the arc of 1.5 pixels at the
    // equator is 3 pixels of the outer rows.
    let row: &[u8] = &[0, 0, 0, 90, 0, 0, 0, 0];
    let got = averaged(&[row, row, row], (8, 3), 1.5 * TAU / 8.0);
    let outer = [0, 0, 30, 30, 30, 0, 0, 0];
    // At the equator, 1.5 pixels: a whole one and a quarter of each neighbour.
    let middle = [0, 0, 15, 60, 15, 0, 0, 0];
    assert_eq!(got, [outer, middle, outer].concat());
}

#[test]
fn a_mean_may_run_off_either_end() {
    let sums = running([[1.0; 3], [2.0; 3], [6.0; 3]].into_iter());
    for (low, high, want) in [
        (0.0, 3.0, 3.0),
        (0.5, 1.0, 1.0),
        (0.5, 1.5, 1.5),
        (-1.0, 1.0, 3.5),
        (2.0, 4.0, 3.5),
        (-3.0, 6.0, 3.0),
        (5.5, 6.5, 3.5),
    ] {
        close(mean_over(&sums, low, high)[2], want, 1e-12);
    }
}
