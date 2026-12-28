//! The frames of the tetrahedral rectangle: that each is one whole copy of the
//! globe, and that the solver finds the one and the slide that suit a world.

// Plane coordinates and vectors have one-letter names.
#![allow(clippy::many_single_char_names)]

use mapalicious::{
    Cuts, Frame, FrameChoice, LandMask, Orientation, Projection, Samples, SearchOptions, Slide,
    Solution, SolveError, Solver, TetraRect, lonlat_from_vector, vector_from_lonlat,
};

const SQRT_3: f64 = 1.732_050_807_568_877_2;
/// The wide frame's height.
const ROW: f64 = SQRT_3 / 2.0;

/// Slides to try: none, ordinary ones, and more than half the period.
const SLIDES: [f64; 5] = [0.0, 0.137, 0.5, 0.999, 1.62];

fn wide(slide: f64) -> TetraRect {
    TetraRect::new().with_frame(Frame::Wide(Slide::new(slide).unwrap()))
}

fn at(map: &TetraRect, x: f64, y: f64) -> [f64; 3] {
    map.inverse(x, y)
        .unwrap_or_else(|| panic!("({x}, {y}) is on the map"))
}

/// The straight distance between two places.
fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

/// Places spread over the globe.
fn places(count: u32) -> impl Iterator<Item = [f64; 3]> {
    (0..count).map(move |i| {
        let t = f64::from(i) + 0.5;
        let lat = (2.0 * t / f64::from(count) - 1.0).asin().to_degrees();
        vector_from_lonlat((t * 137.507_764) % 360.0 - 180.0, lat)
    })
}

#[test]
fn a_slide_is_from_nought_up_to_two() {
    for good in [0.0, 0.3, 1.0, 2.0_f64.next_down()] {
        assert_eq!(Slide::new(good).unwrap().get().to_bits(), good.to_bits());
    }
    for bad in [-1e-9, 2.0, 7.0, f64::NAN, f64::INFINITY, -f64::INFINITY] {
        assert_eq!(Slide::new(bad), None, "{bad}");
    }
}

#[test]
fn the_frames_have_their_sizes() {
    let classic = TetraRect::new();
    assert_eq!(classic.frame(), Frame::Classic);
    let e = classic.extent();
    assert_eq!(
        (e.x_max.to_bits(), e.y_max.to_bits()),
        (SQRT_3.to_bits(), 1f64.to_bits())
    );
    let map = wide(0.25);
    assert_eq!(map.frame(), Frame::Wide(Slide::new(0.25).unwrap()));
    let e = map.extent();
    assert_eq!((e.x_min, e.y_min), (0.0, 0.0));
    assert_eq!(
        (e.x_max.to_bits(), e.y_max.to_bits()),
        (2f64.to_bits(), ROW.to_bits())
    );
    for (x, y) in [
        (-1e-9, 0.1),
        (2.000_001, 0.1),
        (0.1, -1e-9),
        (0.1, 0.9),
        (f64::NAN, 0.1),
    ] {
        assert_eq!(map.inverse(x, y), None, "({x}, {y})");
    }
    assert!(map.inverse(2.0, ROW).is_some());
    let back = map.with_frame(Frame::Classic);
    assert_eq!(back.inverse(0.3, 0.9), classic.inverse(0.3, 0.9));
}

/// Where on the map a place is shown, found by Newton's method from every point
/// of a grid that comes near it.
fn shown(map: &TetraRect, grid: &[((f64, f64), [f64; 3])], place: [f64; 3]) -> Vec<(f64, f64)> {
    let e = map.extent();
    let inside = |x: f64, y: f64| (x.clamp(e.x_min, e.x_max), y.clamp(e.y_min, e.y_max));
    let mut found: Vec<(f64, f64)> = Vec::new();
    for &((mut x, mut y), v) in grid {
        if apart(v, place) > 0.1 {
            continue;
        }
        for _ in 0..30 {
            let here = at(map, x, y);
            let h = 1e-6;
            // Differences away from whichever side is near.
            let hx = if x > 1.0 { -h } else { h };
            let hy = if y > 0.4 { -h } else { h };
            let (dx, dy) = (at(map, x + hx, y), at(map, x, y + hy));
            let dx: [f64; 3] = std::array::from_fn(|i| (dx[i] - here[i]) / hx);
            let dy: [f64; 3] = std::array::from_fn(|i| (dy[i] - here[i]) / hy);
            let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
            let off: [f64; 3] = std::array::from_fn(|i| place[i] - here[i]);
            let (a, b, c) = (dot(dx, dx), dot(dx, dy), dot(dy, dy));
            let (p, q) = (dot(dx, off), dot(dy, off));
            let det = a * c - b * b;
            (x, y) = inside(x + (c * p - b * q) / det, y + (a * q - b * p) / det);
        }
        let new = found.iter().all(|&(a, b)| (a - x).hypot(b - y) > 1e-5);
        if apart(at(map, x, y), place) < 1e-9 && new {
            found.push((x, y));
        }
    }
    found
}

/// Every place of the globe is on the wide map, and once, wherever it is slid.
#[test]
fn each_place_is_shown_once() {
    for slide in SLIDES {
        let map = wide(slide);
        let grid: Vec<_> = (0..=44)
            .flat_map(|j| (0..=100).map(move |i| (i, j)))
            .map(|(i, j)| {
                let (x, y) = (f64::from(i) / 50.0, f64::from(j) / 44.0 * ROW);
                ((x, y), at(&map, x, y))
            })
            .collect();
        for place in places(60) {
            let found = shown(&map, &grid, place);
            assert_eq!(found.len(), 1, "slide {slide}, {place:?}: {found:?}");
        }
    }
}

/// The long sides fold about the vertices, and the short ones are one cut.
#[test]
fn paired_border_points_show_the_same_place() {
    for slide in SLIDES {
        let map = wide(slide);
        for k in 0..=200 {
            let x = f64::from(k) / 100.0;
            // Vertices are at whole numbers of the row along the bottom, and
            // half way between them along the top: the map turns half round
            // about each.
            for (y, vertex) in [(0.0, -slide), (ROW, 0.5 - slide)] {
                let vertex = vertex.rem_euclid(1.0);
                let mut other = 2.0 * vertex - x;
                // The row repeats every 2.
                other = other.rem_euclid(2.0);
                assert!(
                    apart(at(&map, x, y), at(&map, other, y)) < 1e-12,
                    "{slide} {x} {y}"
                );
            }
            let y = f64::from(k) / 200.0 * ROW;
            assert!(
                apart(at(&map, 0.0, y), at(&map, 2.0, y)) < 1e-12,
                "{slide} {y}"
            );
        }
    }
}

/// The cuts run between corners of the tetrahedron, which are those of a cube,
/// and are the border once over.
#[test]
fn the_cuts_are_the_border_once() {
    let corner = |v: [f64; 3]| v.iter().all(|c| (c.abs() - 1.0 / SQRT_3).abs() < 1e-12);
    for slide in SLIDES {
        let map = wide(slide);
        let cuts = map.cuts();
        assert_eq!(cuts.len(), 3);
        let length = |line: &[(f64, f64)]| (line[1].0 - line[0].0).hypot(line[1].1 - line[0].1);
        for (line, want) in cuts.iter().zip([1.0, 1.0, ROW]) {
            assert_eq!(line.len(), 2);
            assert!((length(line) - want).abs() < 1e-12, "{line:?}");
        }
        // The long sides' cuts end on corners.
        for line in &cuts[..2] {
            for &(x, y) in line {
                assert!(corner(at(&map, x, y)), "{slide}: ({x}, {y})");
            }
        }
        // Every place of the border is on a cut.
        let on: Vec<[f64; 3]> = cuts
            .iter()
            .flat_map(|line| {
                (0..=2000).map(|i| {
                    let t = f64::from(i) / 2000.0;
                    at(
                        &map,
                        line[0].0 + t * (line[1].0 - line[0].0),
                        line[0].1 + t * (line[1].1 - line[0].1),
                    )
                })
            })
            .collect();
        for k in 0..50 {
            let t = (f64::from(k) + 0.3) / 50.0;
            for (x, y) in [
                (2.0 * t, 0.0),
                (2.0 * t, ROW),
                (0.0, ROW * t),
                (2.0, ROW * t),
            ] {
                let place = at(&map, x, y);
                let near = on.iter().map(|&v| apart(v, place)).fold(9.0, f64::min);
                assert!(near < 0.002, "{slide}: ({x}, {y}) is {near} from a cut");
            }
        }
    }
}

/// The area of the globe shown, from the map's own derivatives. It is counted
/// with its sign, which is that of the classic frame: the globe is seen from
/// outside, not mirrored.
#[test]
fn the_area_is_the_whole_sphere() {
    for map in [TetraRect::new(), wide(0.0), wide(0.4)] {
        let e = map.extent();
        let (columns, rows) = (200_u16, 100_u16);
        let (w, h) = (e.x_max / f64::from(columns), e.y_max / f64::from(rows));
        let mut sum = 0.0;
        for j in 0..rows {
            for i in 0..columns {
                let x = (f64::from(i) + 0.5) * w;
                let y = (f64::from(j) + 0.5) * h;
                let step = 1e-6;
                let dx = [at(&map, x + step, y), at(&map, x - step, y)];
                let dy = [at(&map, x, y + step), at(&map, x, y - step)];
                let a: [f64; 3] = std::array::from_fn(|k| (dx[0][k] - dx[1][k]) / (2.0 * step));
                let b: [f64; 3] = std::array::from_fn(|k| (dy[0][k] - dy[1][k]) / (2.0 * step));
                let cross = [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                ];
                let here = at(&map, x, y);
                sum += (0..3).map(|k| cross[k] * here[k]).sum::<f64>() * w * h;
            }
        }
        let sphere = 4.0 * std::f64::consts::PI;
        assert!((sum / sphere - 1.0).abs() < 1e-4, "{e:?}: {sum}");
    }
}

/// The two frames are windows on one plane. The lattice's point `(p, q)`, in
/// face sides along its two directions, is at `((q + 1) sqrt(3) / 2, p + q / 2)`
/// in the classic frame, and in the wide one, slid by `s`, `p` rows up and
/// `q + p / 2 - s` along.
#[test]
fn the_wide_frame_shows_the_classic_frames_plane() {
    let classic = TetraRect::new();
    let mut compared = 0;
    for slide in [0.0, 0.3, 1.4] {
        let map = wide(slide);
        for i in 0..=20 {
            for j in -20..=20 {
                let (p, q) = (f64::from(i) / 20.0, f64::from(j) / 20.0);
                let (x, y) = (q + p / 2.0 - slide, p * ROW);
                let here = ((q + 1.0) * ROW, p + q / 2.0);
                let (Some(got), Some(want)) = (map.inverse(x, y), classic.inverse(here.0, here.1))
                else {
                    continue;
                };
                assert!(apart(got, want) < 1e-12, "{slide} ({p}, {q})");
                compared += 1;
            }
        }
    }
    assert!(compared > 500, "{compared}");
}

/// The columns of the rotation taking `from`'s places to `to`'s, from two of
/// them and what is square to both.
fn rotation(from: [[f64; 3]; 2], to: [[f64; 3]; 2]) -> impl Fn([f64; 3]) -> [f64; 3] {
    let frame = |[a, b]: [[f64; 3]; 2]| {
        let dot: f64 = (0..3).map(|i| a[i] * b[i]).sum();
        let b: [f64; 3] = std::array::from_fn(|i| b[i] - dot * a[i]);
        let long = b.iter().map(|c| c * c).sum::<f64>().sqrt();
        let b = b.map(|c| c / long);
        let c = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        [a, b, c]
    };
    let (from, to) = (frame(from), frame(to));
    move |v| {
        let along = from.map(|axis| (0..3).map(|i| axis[i] * v[i]).sum::<f64>());
        std::array::from_fn(|i| (0..3).map(|k| along[k] * to[k][i]).sum())
    }
}

#[test]
fn a_slide_of_one_is_a_rotation() {
    let (one, other) = (wide(0.2), wide(1.2));
    let points = [(0.3, 0.2), (1.4, 0.7)];
    let turn = rotation(
        points.map(|(x, y)| at(&one, x, y)),
        points.map(|(x, y)| at(&other, x, y)),
    );
    let mut moved = 0.0_f64;
    for i in 0..=40 {
        for j in 0..=20 {
            let (x, y) = (f64::from(i) / 20.0, f64::from(j) / 20.0 * ROW);
            let (a, b) = (at(&one, x, y), at(&other, x, y));
            assert!(apart(turn(a), b) < 1e-12, "({x}, {y})");
            moved = moved.max(apart(a, b));
        }
    }
    assert!(moved > 1.0, "it turns something: {moved}");
}

/// Land everywhere but within `radius` degrees of the cuts of the wide map at
/// `slide`, in its rest position.
fn moat(slide: f64, radius: f64) -> LandMask {
    let map = wide(slide);
    let cut: Vec<[f64; 3]> = map
        .cuts()
        .iter()
        .flat_map(|line| {
            (0..=300).map(|i| {
                let t = f64::from(i) / 300.0;
                at(
                    &map,
                    line[0].0 + t * (line[1].0 - line[0].0),
                    line[0].1 + t * (line[1].1 - line[0].1),
                )
            })
        })
        .collect();
    let least = radius.to_radians().cos();
    let (width, height) = (360_u16, 180_u16);
    let land: Vec<bool> = (0..height)
        .flat_map(|row| (0..width).map(move |column| (row, column)))
        .map(|(row, column)| {
            let v = vector_from_lonlat(f64::from(column) - 179.5, 89.5 - f64::from(row));
            !cut.iter()
                .any(|c| v[0] * c[0] + v[1] * c[1] + v[2] * c[2] > least)
        })
        .collect();
    LandMask::from_bools(width.into(), height.into(), &land).unwrap()
}

/// With sea only along one slide's cut, that slide is found.
#[test]
fn the_slide_that_a_world_calls_for_is_found() {
    let samples = Samples::dense(&TetraRect::new());
    for slide in [0.3125, 0.75] {
        let mask = moat(slide, 4.0);
        let solver = Solver::new(&mask, &samples).unwrap();
        let (score, got) = solver.score_wide(Orientation::IDENTITY).unwrap();
        assert!(score.cut < 1e-3, "{slide}: {score:?}");
        assert!((got.get() - slide).abs() < 0.02, "{} {slide}", got.get());
        assert!(solver.score(Orientation::IDENTITY).cut > 0.3);
    }
}

/// The share of a map's cuts that is land, measured along them.
fn torn(map: &TetraRect, mask: &LandMask, q: Orientation) -> f64 {
    let e = map.extent();
    let (mut land, mut all) = (0.0, 0.0);
    for line in map.cuts() {
        let [a, b] = [line[0], line[1]];
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        let count = 3000_u32;
        let on = (0..count)
            .filter(|&i| {
                let t = (f64::from(i) + 0.5) / f64::from(count);
                // Just inside, as the other bank is the same land or the next.
                let x = (a.0 + t * (b.0 - a.0)).clamp(e.x_min + 1e-4, e.x_max - 1e-4);
                let y = (a.1 + t * (b.1 - a.1)).clamp(e.y_min + 1e-4, e.y_max - 1e-4);
                let (lon, lat) = lonlat_from_vector(q.rotate(at(map, x, y)));
                mask.at(lon, lat)
            })
            .count();
        land += f64::from(u32::try_from(on).unwrap()) / f64::from(count) * length;
        all += length;
    }
    land / all
}

/// Blocks of land, so that any cut crosses some.
fn blocks() -> LandMask {
    let land: Vec<bool> = (0..360 * 180)
        .map(|i| (i % 360 / 37 + i / 360 / 23) % 3 == 0)
        .collect();
    LandMask::from_bools(360, 180, &land).unwrap()
}

/// The judge's cut is that of the frame it names, along its cuts.
#[test]
fn the_wide_cut_is_along_the_frames_own_cuts() {
    let (mask, samples) = (blocks(), Samples::dense(&TetraRect::new()));
    let solver = Solver::new(&mask, &samples).unwrap();
    for q in [
        [1.0, 0.0, 0.0, 0.0],
        [0.4, -0.3, 0.7, 0.2],
        [0.1, 0.9, -0.2, 0.3],
    ] {
        let q = Orientation::new(q[0], q[1], q[2], q[3]).unwrap();
        let (score, slide) = solver.score_wide(q).unwrap();
        let map = wide(slide.get());
        let want = torn(&map, &mask, q);
        assert!((score.cut - want).abs() < 0.005, "{} {want}", score.cut);
        // And no slide tried would have cut through much less.
        for k in 0..64 {
            let other = torn(&wide(f64::from(k) / 64.0), &mask, q);
            assert!(other > score.cut - 0.005, "{k}: {other} {}", score.cut);
        }
        // Shape and size are those of the classic frame.
        let classic = solver.score(q);
        assert_eq!(score.shape_excess.to_bits(), classic.shape_excess.to_bits());
        assert_eq!(score.misscaled.to_bits(), classic.misscaled.to_bits());
    }
}

fn short(frame: FrameChoice) -> SearchOptions {
    SearchOptions {
        frame,
        trials: 2000,
        keep: 6,
        steps: vec![0.06, 0.02, 0.007, 0.003],
        tries: 24,
        ..SearchOptions::default()
    }
}

fn solve(mask: &LandMask, frame: FrameChoice) -> Solution {
    let map = TetraRect::new();
    let (samples, judge) = (Samples::new(&map), Samples::dense(&map));
    let solver = Solver::new(mask, &samples).unwrap();
    solver.solve(short(frame), &judge, |_| {}).unwrap()
}

/// The cost that the choice is made by, within one tier.
fn worth(found: &Solution) -> (mapalicious::Tier, f64) {
    let s = found.score;
    (found.tier, s.shape_excess + 0.1 * s.cut)
}

/// What `auto` gives is what the better of the two frames gives alone.
#[test]
fn auto_is_the_better_of_the_two() {
    let mut picked = Vec::new();
    for mask in [blocks(), moat(0.3125, 12.0)] {
        let [auto, classic, across] =
            [FrameChoice::Auto, FrameChoice::Classic, FrameChoice::Wide].map(|f| solve(&mask, f));
        assert_eq!(classic.frame, Frame::Classic);
        assert!(matches!(across.frame, Frame::Wide(_)));
        let want = if worth(&across) < worth(&classic) {
            &across
        } else {
            &classic
        };
        assert_eq!(&auto, want);
        picked.push(auto.frame != Frame::Classic);
    }
    // The world with a moat along a wide cut is given the wide frame.
    assert!(picked[1]);
}

#[test]
fn samples_without_the_wide_frame_search_the_classic_one() {
    let mask = blocks();
    let map = TetraRect::new();
    let (without, judge) = (Samples::classic(&map), Samples::dense_classic(&map));
    assert!(!without.has_wide() && !judge.has_wide());
    assert!(Samples::new(&map).has_wide() && Samples::dense(&map).has_wide());
    let solver = Solver::new(&mask, &without).unwrap();
    assert_eq!(solver.score_wide(Orientation::IDENTITY), None);
    let got = solver
        .solve(short(FrameChoice::Auto), &judge, |_| {})
        .unwrap();
    let want = solver
        .solve(short(FrameChoice::Classic), &judge, |_| {})
        .unwrap();
    assert_eq!(got, want);
    assert_eq!(
        solver.solve(short(FrameChoice::Wide), &judge, |_| {}),
        Err(SolveError::NoWide)
    );
    // Nor can one side of the two do without.
    let full = Samples::new(&map);
    let searched = Solver::new(&mask, &full).unwrap();
    assert_eq!(
        searched.solve(short(FrameChoice::Wide), &judge, |_| {}),
        Err(SolveError::NoWide)
    );
    assert!(SolveError::NoWide.to_string().contains("wide frame"));
}
