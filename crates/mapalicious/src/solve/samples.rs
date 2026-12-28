//! The places of the map that an orientation is judged by. They are fixed to
//! the map, so they are worked out once and only turned from then on.

use super::{Score, Solver};
use crate::tetra::{CLASSIC, ROW, WIDE};
use crate::{Orientation, Slide, TetraRect};

/// Border samples to a side, on average: a long side has more of them than a
/// short one, each standing for the same length.
const SIDE: u16 = 400;
/// How far inside the border they lie.
const INSET: f64 = 1e-4;
/// The grid the distortion is measured on, columns by rows.
const GRID: (u16, u16) = (460, 265);
/// The half step of the central differences.
const STEP: f64 = 2e-5;
/// The interior samples: a regular grid this many columns by rows, taken from
/// [`GRID`]. It stands for the whole map far more evenly than the same number
/// of places picked at random.
const PICK: (u16, u16) = (110, 64);
/// The same for judging.
const DENSE_SIDE: u16 = 4000;
/// The wide frame's border: the samples along each long side and each bank of
/// the short side, and the slides tried, which divide 1 into as many parts.
const WIDE_PARTS: (u16, u16, u16) = (400, 100, 16);
/// The same for judging.
const DENSE_WIDE_PARTS: (u16, u16, u16) = (4000, 500, 256);
/// An area scale outside these is a gross error of size.
const SCALES: (f64, f64) = (0.6, 1.67);

/// The sample points of a map at rest, as unit vectors, and for each one inside
/// what it counts for.
#[derive(Clone, Debug, PartialEq)]
pub struct Samples {
    border: Vec<[f64; 3]>,
    interior: Vec<[f64; 3]>,
    globe: Vec<f64>,
    excess: Vec<f64>,
    misscaled: Vec<bool>,
    /// The wide frame's border, if it can be searched for.
    wide: Option<WideBorder>,
}

/// The border of the wide frame at each slide tried. Its long sides show the
/// same places at any slide, turned along the row, so they are kept once.
#[derive(Clone, Debug, PartialEq)]
struct WideBorder {
    long: Vec<[f64; 3]>,
    /// Both banks of the short side, a slide after another.
    short: Vec<[f64; 3]>,
    /// Samples of `short` to a slide.
    each: usize,
    judge: Judge,
}

/// How an orientation is judged against a wide border. It is carried with the
/// border, so that a program which makes none, as the web page's does, has none
/// of its code.
#[derive(Clone, Copy, Debug)]
pub(super) struct Judge(pub(super) fn(&Solver<'_>, Orientation) -> (Score, Slide));

/// There is only one, and borders are told apart by their samples.
impl PartialEq for Judge {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl WideBorder {
    fn new(map: &TetraRect, (long, short, slides): (u16, u16, u16)) -> Self {
        let along = |y: f64| (0..long).map(move |i| map.slid(0.0, centred(0.0, WIDE, i, long), y));
        let banks = (0..slides).flat_map(|k| {
            let slide = f64::from(k) / f64::from(slides);
            // Just inside the left side, and just inside the right.
            [slide + INSET, slide - INSET]
                .into_iter()
                .flat_map(move |x| {
                    (0..short).map(move |j| map.slid(0.0, x, centred(0.0, ROW, j, short)))
                })
        });
        Self {
            long: along(INSET).chain(along(ROW - INSET)).collect(),
            short: banks.collect(),
            each: 2 * usize::from(short),
            // The method by name will not do for every solver's lifetime.
            #[allow(clippy::redundant_closure_for_method_calls)]
            judge: Judge(|solver, q| solver.judge_wide(q)),
        }
    }
}

/// Samples laid out as a shader takes them, in 32-bit floats.
#[derive(Clone, Debug, PartialEq)]
pub struct PackedSamples {
    /// Each border point's vector, and a zero.
    pub border: Vec<f32>,
    /// Each interior point's vector, and the area it stands for.
    pub interior: Vec<f32>,
    /// For each interior point its excess, and 1 if it is mis-scaled.
    pub marks: Vec<f32>,
    /// The wide frame's long sides, as `border`. These four are empty or zero
    /// without the wide frame's border.
    pub sides: Vec<f32>,
    /// Both banks of its short side at each slide tried, a slide after
    /// another.
    pub banks: Vec<f32>,
    /// Points of `banks` to a slide.
    pub each: usize,
    /// The part of the wide frame's cut that its long sides are.
    pub long_share: f32,
}

/// Samples that cannot be used: none on the border or inside, lists of
/// different lengths, or a weight that is not a positive number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadSamples;

impl std::fmt::Display for BadSamples {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the solver's samples do not fit together")
    }
}

impl std::error::Error for BadSamples {}

/// How a map stretches the globe at one place of the plane.
#[derive(Clone, Copy, Debug)]
struct Stretch {
    /// The longer axis of the ellipse a small circle becomes over the shorter.
    anisotropy: f64,
    /// Area on the globe per area of the plane.
    area: f64,
}

/// The vector shown at a plane point inside the classic frame.
fn seen(map: &TetraRect, x: f64, y: f64) -> [f64; 3] {
    map.classic(x, y)
}

/// From central differences, as the Python measures it.
#[allow(clippy::many_single_char_names, reason = "the metric's usual names")]
fn stretch(map: &TetraRect, x: f64, y: f64) -> Stretch {
    let slope = |a: [f64; 3], b: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|i| (a[i] - b[i]) / (2.0 * STEP))
    };
    let dx = slope(seen(map, x + STEP, y), seen(map, x - STEP, y));
    let dy = slope(seen(map, x, y + STEP), seen(map, x, y - STEP));
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (e, f, g) = (dot(dx, dx), dot(dx, dy), dot(dy, dy));
    let trace = e + g;
    let det = (e * g - f * f).max(1e-30);
    let disc = (trace * trace / 4.0 - det).max(0.0).sqrt();
    Stretch {
        anisotropy: ((trace / 2.0 + disc) / (trace / 2.0 - disc).max(1e-30)).sqrt(),
        area: det.sqrt(),
    }
}

/// Whether sizes are grossly wrong where areas are `scale` times the median.
fn grossly(scale: f64) -> bool {
    scale < SCALES.0 || scale > SCALES.1
}

/// Place `index` of `count` evenly spaced from `from` to `to`, ends included.
fn spaced(from: f64, to: f64, index: u16, count: u16) -> f64 {
    from + f64::from(index) / f64::from(count - 1) * (to - from)
}

/// Where grid point `(column, row)` is.
fn grid_point(column: u16, row: u16) -> (f64, f64) {
    let e = CLASSIC;
    let margin = 3.0 * STEP;
    (
        spaced(e.x_min + margin, e.x_max - margin, column, GRID.0),
        spaced(e.y_min + margin, e.y_max - margin, row, GRID.1),
    )
}

/// The median of `areas`.
#[cfg(test)]
fn median_area(areas: &mut [f64]) -> f64 {
    areas.sort_unstable_by(f64::total_cmp);
    let n = areas.len();
    f64::midpoint(areas[(n - 1) / 2], areas[n / 2])
}

/// The middle of part `index` of `count` equal parts from `from` to `to`.
fn centred(from: f64, to: f64, index: u16, count: u16) -> f64 {
    from + (f64::from(index) + 0.5) / f64::from(count) * (to - from)
}

/// [`grid_median`], which is the same for every map. Working it out takes a
/// sort of the whole grid, which would add to the browser's download.
const GRID_MEDIAN: f64 = 7.957_837_215_926_459;

/// The median area scale of the whole [`GRID`], which areas are measured
/// against.
#[cfg(test)]
fn grid_median(map: &TetraRect) -> f64 {
    let mut areas: Vec<f64> = (0..GRID.1)
        .flat_map(|row| (0..GRID.0).map(move |column| (column, row)))
        .map(|(column, row)| {
            let (x, y) = grid_point(column, row);
            stretch(map, x, y).area
        })
        .collect();
    median_area(&mut areas)
}

/// `4 * side` points just inside the border, evenly spaced along its length, so
/// that the share of them on land is the share of the cut that is: the bottom,
/// the top, the left side and the right.
fn border_points(side: u16) -> impl Iterator<Item = (f64, f64)> {
    let e = CLASSIC;
    let (width, height) = (e.x_max - e.x_min, e.y_max - e.y_min);
    // Of the points to a long side and a short one together, the long's part.
    let long = (2.0 * f64::from(side) * width / (width + height)).round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "less than twice the side"
    )]
    let long = long as u16;
    let short = 2 * side - long;
    let along = move |i| centred(e.x_min, e.x_max, i, long);
    let up = move |i| centred(e.y_min, e.y_max, i, short);
    (0..long)
        .map(move |i| (along(i), e.y_min + INSET))
        .chain((0..long).map(move |i| (along(i), e.y_max - INSET)))
        .chain((0..short).map(move |i| (e.x_min + INSET, up(i))))
        .chain((0..short).map(move |i| (e.x_max - INSET, up(i))))
}

/// The vectors shown at [`border_points`].
fn border_of(map: &TetraRect, side: u16) -> Vec<[f64; 3]> {
    border_points(side).map(|(x, y)| seen(map, x, y)).collect()
}

/// The middle of the longest run of the least of `counts`, the first of equally
/// long ones. `counts` must not be empty.
fn middle_of_least(counts: &[usize]) -> usize {
    let least = counts.iter().copied().min().expect("some counts");
    let (mut at, mut longest, mut run) = (0, 0, 0);
    for (i, &count) in counts.iter().enumerate() {
        run = if count == least { run + 1 } else { 0 };
        if run > longest {
            longest = run;
            at = i - run / 2;
        }
    }
    at
}

/// The index along a side of `of` points that sample `index` of `count` takes:
/// the middle of its share.
fn middle(index: u16, count: u16, of: u16) -> u16 {
    let at = (2 * u32::from(index) + 1) * u32::from(of) / (2 * u32::from(count));
    u16::try_from(at).expect("less than the side")
}

impl Samples {
    /// The samples of the tetrahedral rectangle, in every [`Frame`]: the map's
    /// own frame makes no difference. The classic frame's border has 1600,
    /// evenly spaced, and the interior is a regular grid weighted by what each
    /// place stands for on the globe. The interior does for the wide frame
    /// too, which holds the same globe once. Takes some tens of milliseconds.
    #[must_use]
    pub fn new(map: &TetraRect) -> Self {
        let mut samples = Self::classic(map);
        samples.wide = Some(WideBorder::new(map, WIDE_PARTS));
        samples
    }

    /// [`new`](Self::new) without the wide frame's border, so that only the
    /// classic frame can be searched for.
    #[must_use]
    pub fn classic(map: &TetraRect) -> Self {
        let border = border_of(map, SIDE);

        let points = (0..PICK.1).flat_map(|row| {
            (0..PICK.0)
                .map(move |column| (middle(column, PICK.0, GRID.0), middle(row, PICK.1, GRID.1)))
        });
        let points: Vec<(f64, f64)> = points
            .map(|(column, row)| grid_point(column, row))
            .collect();
        Self::interior_of(map, border, &points, GRID_MEDIAN)
    }

    /// Far more samples of the same map, to judge what a search arrives at. A
    /// search ends where its own samples flatter it most, so its scores on them
    /// read low; [`Search::finish`](super::Search::finish) takes these instead.
    /// The interior is the middle of every cell of a 460 by 265 grid, and the
    /// border has 16,000. Takes some tens of milliseconds.
    #[must_use]
    pub fn dense(map: &TetraRect) -> Self {
        let mut samples = Self::dense_classic(map);
        // Every slide the judge may choose.
        samples.wide = Some(WideBorder::new(map, DENSE_WIDE_PARTS));
        samples
    }

    /// [`dense`](Self::dense) without the wide frame's border.
    #[must_use]
    pub fn dense_classic(map: &TetraRect) -> Self {
        let e = CLASSIC;
        let points: Vec<(f64, f64)> = (0..GRID.1)
            .flat_map(|row| (0..GRID.0).map(move |column| (column, row)))
            .map(|(column, row)| {
                (
                    centred(e.x_min, e.x_max, column, GRID.0),
                    centred(e.y_min, e.y_max, row, GRID.1),
                )
            })
            .collect();
        let border = border_of(map, DENSE_SIDE);
        Self::interior_of(map, border, &points, GRID_MEDIAN)
    }

    /// The samples at these plane points, with areas against `median`.
    fn interior_of(
        map: &TetraRect,
        border: Vec<[f64; 3]>,
        points: &[(f64, f64)],
        median: f64,
    ) -> Self {
        let mut samples = Self {
            border,
            interior: Vec::with_capacity(points.len()),
            globe: Vec::with_capacity(points.len()),
            excess: Vec::with_capacity(points.len()),
            misscaled: Vec::with_capacity(points.len()),
            wide: None,
        };
        for &(x, y) in points {
            let s = stretch(map, x, y);
            let scale = s.area / median;
            samples.interior.push(seen(map, x, y));
            // The places are even on the plane, so each stands for as much of
            // the globe as the map's areas are large there. The Python takes
            // one over that. Against the median, which changes no share.
            samples.globe.push(scale);
            samples.excess.push((s.anisotropy - 1.0).max(0.0));
            samples.misscaled.push(grossly(scale));
        }
        samples
    }

    /// Samples from their parts, such as those of the reference fixtures.
    ///
    /// # Errors
    ///
    /// [`BadSamples`] if `border` or `interior` is empty, `globe`, `excess` and
    /// `misscaled` are not as long as `interior`, a weight in `globe` is not a
    /// positive number, or an excess is not a number of at least 0.
    pub fn from_parts(
        border: Vec<[f64; 3]>,
        interior: Vec<[f64; 3]>,
        globe: Vec<f64>,
        excess: Vec<f64>,
        misscaled: Vec<bool>,
    ) -> Result<Self, BadSamples> {
        let n = interior.len();
        let lengths = globe.len() == n && excess.len() == n && misscaled.len() == n;
        if border.is_empty()
            || n == 0
            || !lengths
            || !globe.iter().all(|&w| w > 0.0 && w.is_finite())
            || !excess.iter().all(|&v| v >= 0.0 && v.is_finite())
        {
            return Err(BadSamples);
        }
        Ok(Self {
            border,
            interior,
            globe,
            excess,
            misscaled,
            wide: None,
        })
    }

    /// These samples for a shader.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, reason = "to the shader's precision")]
    pub fn packed(&self) -> PackedSamples {
        let with = |v: [f64; 3], w: f64| [v[0], v[1], v[2], w].map(|c| c as f32);
        let points = |of: &[[f64; 3]]| of.iter().flat_map(|&v| with(v, 0.0)).collect();
        let wide = self.wide.as_ref();
        PackedSamples {
            border: points(&self.border),
            sides: wide.map_or_else(Vec::new, |w| points(&w.long)),
            banks: wide.map_or_else(Vec::new, |w| points(&w.short)),
            each: wide.map_or(0, |w| w.each),
            // As `wide_cut` weighs them: by length.
            long_share: wide.map_or(0.0, |_| (WIDE / (WIDE + ROW)) as f32),
            interior: self
                .interior
                .iter()
                .zip(&self.globe)
                .flat_map(|(&v, &globe)| with(v, globe))
                .collect(),
            marks: self
                .excess
                .iter()
                .zip(&self.misscaled)
                .flat_map(|(&e, &m)| [e as f32, f32::from(u8::from(m))])
                .collect(),
        }
    }

    /// Whether the wide frame's border is here, so that it can be searched
    /// for.
    #[must_use]
    pub fn has_wide(&self) -> bool {
        self.wide.is_some()
    }

    pub(super) fn judge(&self) -> Option<Judge> {
        self.wide.as_ref().map(|wide| wide.judge)
    }

    /// The share of the wide frame's border that is land at the slide where
    /// that is least, and the slide. Of slides that are equally good, the
    /// middle of the longest run of them, which leaves the land furthest off.
    /// `enough` is asked about the least the share can be, the long sides
    /// being the same at any slide, and if it says so that is given instead.
    /// `None` without a wide border.
    #[allow(clippy::cast_precision_loss, reason = "counts of samples")]
    pub(super) fn wide_cut(
        &self,
        is_land: impl Fn(&[f64; 3]) -> bool,
        enough: impl Fn(f64) -> bool,
    ) -> Option<(f64, Slide)> {
        let wide = self.wide.as_ref()?;
        let count = |points: &[[f64; 3]]| points.iter().filter(|v| is_land(v)).count();
        // The two long sides are 2 face sides each, and the two banks of the
        // short one `ROW` each.
        let share = |long: usize, short: usize| {
            (2.0 * WIDE * long as f64 / wide.long.len() as f64
                + 2.0 * ROW * short as f64 / wide.each as f64)
                / (2.0 * (WIDE + ROW))
        };
        let long = count(&wide.long);
        if enough(share(long, 0)) {
            return Some((share(long, 0), Slide::default()));
        }
        let counts: Vec<usize> = wide.short.chunks(wide.each).map(count).collect();
        let at = middle_of_least(&counts);
        let slide = Slide::new(at as f64 / counts.len() as f64).expect("less than 1");
        Some((share(long, counts[at]), slide))
    }

    /// The points just inside the border of the classic frame.
    #[must_use]
    pub fn border(&self) -> &[[f64; 3]] {
        &self.border
    }

    /// The points inside the map.
    #[must_use]
    pub fn interior(&self) -> &[[f64; 3]] {
        &self.interior
    }

    /// For each interior point, the area of the globe it stands for.
    #[must_use]
    pub fn globe(&self) -> &[f64] {
        &self.globe
    }

    /// For each interior point, how far its shapes are from true: anisotropy
    /// less 1.
    #[must_use]
    pub fn excess(&self) -> &[f64] {
        &self.excess
    }

    /// For each interior point, whether sizes there are grossly wrong.
    #[must_use]
    pub fn misscaled(&self) -> &[bool] {
        &self.misscaled
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::HashSet;

    use super::*;
    use crate::tetra::mesh_support::{read_f64, read_i32, read_u8};
    use crate::{Frame, Projection};

    fn vectors(name: &str) -> Vec<[f64; 3]> {
        let a = read_f64(name);
        a.data.chunks(3).map(|v| [v[0], v[1], v[2]]).collect()
    }

    #[track_caller]
    fn close(got: &[[f64; 3]], want: &[[f64; 3]], tolerance: f64) {
        assert_eq!(got.len(), want.len());
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            for axis in 0..3 {
                assert!((g[axis] - w[axis]).abs() < tolerance, "{i}: {g:?} {w:?}");
            }
        }
    }

    #[test]
    fn packing_keeps_each_sample_with_its_own() {
        let samples = Samples::from_parts(
            vec![[1.0, 2.0, 3.0]],
            vec![[4.0, 5.0, 6.0], [7.0, 8.0, 9.0]],
            vec![10.0, 11.0],
            vec![0.5, 0.25],
            vec![true, false],
        )
        .unwrap();
        let want = PackedSamples {
            border: vec![1.0, 2.0, 3.0, 0.0],
            interior: vec![4.0, 5.0, 6.0, 10.0, 7.0, 8.0, 9.0, 11.0],
            marks: vec![0.5, 1.0, 0.25, 0.0],
            sides: vec![],
            banks: vec![],
            each: 0,
            long_share: 0.0,
        };
        assert_eq!(samples.packed(), want);
    }

    /// The wide border goes to a shader as it is, with what its long sides
    /// count for: 4 face sides of the 4 + sqrt(3) there are.
    #[test]
    fn packing_keeps_the_wide_border_in_its_slides() {
        let samples = Samples::new(&TetraRect::new());
        let (wide, packed) = (samples.wide.as_ref().unwrap(), samples.packed());
        assert_eq!(
            (packed.sides.len(), packed.banks.len()),
            (4 * 800, 4 * 200 * 16)
        );
        assert_eq!(packed.each, 200);
        assert!((f64::from(packed.long_share) - 4.0 / (4.0 + 3f64.sqrt())).abs() < 1e-7);
        for (got, want) in [(&packed.sides, &wide.long), (&packed.banks, &wide.short)] {
            for (got, want) in got.chunks(4).zip(want) {
                #[allow(clippy::cast_possible_truncation)]
                let want = [want[0] as f32, want[1] as f32, want[2] as f32, 0.0];
                assert_eq!(got, want);
            }
        }
    }

    /// The Python's border places, seen here. It has as many on a short side
    /// as on a long one, so where ours lie is checked by
    /// `each_border_sample_stands_for_the_same_length` instead.
    #[test]
    fn the_borders_places_are_seen_as_the_python_sees_them() {
        let map = TetraRect::new();
        let points = read_f64("solver/samples/border_points.npy");
        let got: Vec<_> = points
            .data
            .chunks(2)
            .map(|p| seen(&map, p[0], p[1]))
            .collect();
        close(&got, &vectors("solver/samples/border_vectors.npy"), 1e-14);
    }

    /// The border's length, `2 (sqrt 3 + 1)`, shared out evenly, to the
    /// rounding of a whole number to a side.
    #[test]
    #[allow(clippy::float_cmp, reason = "set to it, not worked out")]
    fn each_border_sample_stands_for_the_same_length() {
        let map = TetraRect::new();
        let e = map.extent();
        let long = 3.0_f64.sqrt();
        for side in [400_u16, 4000] {
            let points: Vec<_> = border_points(side).collect();
            assert_eq!(points.len(), 4 * usize::from(side));
            let each = 2.0 * (long + 1.0) / (4.0 * f64::from(side));
            // The places along each side, by the one coordinate that changes.
            let along = |low: bool, to: f64| -> Vec<f64> {
                let on = points
                    .iter()
                    .filter(|p| if low { p.1 == to } else { p.0 == to });
                on.map(|p| if low { p.0 } else { p.1 }).collect()
            };
            let sides = [
                (long, along(true, e.y_min + INSET)),
                (long, along(true, e.y_max - INSET)),
                (1.0, along(false, e.x_min + INSET)),
                (1.0, along(false, e.x_max - INSET)),
            ];
            let mut counted = 0;
            for (length, at) in sides {
                counted += at.len();
                #[allow(clippy::cast_precision_loss, reason = "a count")]
                let step = length / at.len() as f64;
                assert!((step / each - 1.0).abs() < 1e-3, "{step} {each}");
                // Half a step from each corner, and a step apart.
                assert!((at[0] - step / 2.0).abs() < 1e-12);
                assert!((length - at[at.len() - 1] - step / 2.0).abs() < 1e-12);
                for two in at.windows(2) {
                    assert!((two[1] - two[0] - step).abs() < 1e-12);
                }
            }
            assert_eq!(counted, points.len());
        }
        let bits = |v: [f64; 3]| v.map(f64::to_bits);
        for (samples, side) in [(Samples::new(&map), 400), (Samples::dense(&map), 4000)] {
            let want: Vec<_> = border_points(side).collect();
            assert_eq!(samples.border().len(), want.len());
            for (got, (x, y)) in samples.border().iter().zip(want) {
                assert_eq!(bits(*got), bits(seen(&map, x, y)));
            }
        }
    }

    /// A cap of radius `r` is `(1 - cos r) / 2` of the globe wherever it is,
    /// however much the map stretches it there: at a corner of the
    /// tetrahedron, where one over the area scale would give twice as much, in
    /// the middle of a face and at a place of no account.
    #[test]
    fn a_cap_counts_for_its_share_of_the_globe() {
        let map = TetraRect::new();
        let c = 1.0 / 3.0_f64.sqrt();
        let odd = [0.3, 0.8, 0.52];
        let norm = odd.iter().map(|v| v * v).sum::<f64>().sqrt();
        let middles = [[c, c, c], [-c, -c, -c], odd.map(|v| v / norm)];
        // What the grids can find of an edge that crosses their cells.
        for (samples, within) in [(Samples::new(&map), 1e-3), (Samples::dense(&map), 1e-4)] {
            let all: f64 = samples.globe().iter().sum();
            for middle in middles {
                for radius in [30.0_f64, 50.0] {
                    let least = radius.to_radians().cos();
                    let got: f64 = samples
                        .interior()
                        .iter()
                        .zip(samples.globe())
                        .filter(|(v, _)| {
                            v.iter().zip(&middle).map(|(a, b)| a * b).sum::<f64>() > least
                        })
                        .map(|(_, w)| w)
                        .sum();
                    let want = (1.0 - least) / 2.0;
                    assert!(
                        (got / all - want).abs() < within,
                        "{middle:?} {radius}: {} {want}",
                        got / all
                    );
                }
            }
        }
    }

    /// The weights are areas of the globe against the median scale, so all of
    /// them, each with its part of the plane, are the whole sphere.
    #[test]
    fn the_weights_add_up_to_the_whole_globe() {
        let map = TetraRect::new();
        let e = map.extent();
        let plane = (e.x_max - e.x_min) * (e.y_max - e.y_min);
        let median = grid_median(&map);
        for (samples, within) in [(Samples::new(&map), 1e-3), (Samples::dense(&map), 1e-6)] {
            #[allow(clippy::cast_precision_loss, reason = "a count")]
            let each = plane / samples.globe().len() as f64;
            let globe = samples.globe().iter().sum::<f64>() * median * each;
            let sphere = 4.0 * std::f64::consts::PI;
            assert!((globe / sphere - 1.0).abs() < within, "{globe}");
        }
    }

    /// The Python's own sample places, measured here.
    #[test]
    fn the_distortion_is_the_pythons() {
        let map = TetraRect::new();
        let median = grid_median(&map);
        let points = read_f64("solver/samples/interior_points.npy");
        let points: Vec<(f64, f64)> = points.data.chunks(2).map(|p| (p[0], p[1])).collect();
        // The Python's picks are grid points by number, row by row.
        let pick = read_i32("solver/samples/interior_pick.npy");
        for (&flat, &(x, y)) in pick.data.iter().zip(&points) {
            let flat = u32::try_from(flat).unwrap();
            let [column, row] = [flat % 460, flat / 460].map(|c| u16::try_from(c).unwrap());
            let got = grid_point(column, row);
            assert!((got.0 - x).abs() < 1e-15 && (got.1 - y).abs() < 1e-15);
        }
        let got = Samples::interior_of(&map, Vec::new(), &points, median);
        close(
            got.interior(),
            &vectors("solver/samples/interior_vectors.npy"),
            // They went through longitude and latitude, and the latitude
            // loses digits near the poles.
            1e-13,
        );
        // The differences lose the digits that the step is short of 1. What a
        // place stands for is the Python's area scale there, not its `globe`,
        // which is one over it: see `a_cap_counts_for_its_share_of_the_globe`.
        for (name, got) in [("scale", got.globe()), ("excess", got.excess())] {
            let want = read_f64(&format!("solver/samples/interior_{name}.npy"));
            assert_eq!(got.len(), want.data.len());
            for (g, w) in got.iter().zip(&want.data) {
                assert!((g - w).abs() < 1e-9, "{name}: {g} {w}");
            }
        }
        let want = read_u8("solver/samples/interior_misscaled.npy");
        let got: Vec<u8> = got.misscaled().iter().map(|&m| u8::from(m)).collect();
        assert_eq!(got, want.data);
    }

    /// The interior is a regular grid: every row holds the same columns, and
    /// each sample sits in the middle of its share of the Python's grid.
    #[test]
    fn the_interior_is_an_even_grid() {
        let map = TetraRect::new();
        let samples = Samples::new(&map);
        assert_eq!(samples.interior().len(), 110 * 64);
        assert_eq!(samples.globe().len(), 110 * 64);
        assert_eq!(samples.excess().len(), 110 * 64);
        assert_eq!(samples.misscaled().len(), 110 * 64);
        // 460 / 110 to a column: the middle of the first share is grid column 2,
        // of the last 457. 265 / 64 to a row: rows 2 and 262.
        for (at, column, row) in [(0, 2, 2), (109, 457, 2), (110 * 63, 2, 262), (111, 6, 6)] {
            let (x, y) = grid_point(column, row);
            let bits = |v: [f64; 3]| v.map(f64::to_bits);
            assert_eq!(bits(samples.interior()[at]), bits(seen(&map, x, y)), "{at}");
        }
    }

    /// Area on the globe for each area of the plane, over the whole map, is the
    /// sphere: `4 pi`.
    #[test]
    fn the_areas_add_up_to_the_sphere() {
        let map = TetraRect::new();
        let e = map.extent();
        let (columns, rows) = (173_u16, 100_u16);
        let mut sum = 0.0;
        for row in 0..rows {
            for column in 0..columns {
                let at = |i: u16, n: u16| (f64::from(i) + 0.5) / f64::from(n);
                let x = e.x_min + at(column, columns) * (e.x_max - e.x_min);
                let y = e.y_min + at(row, rows) * (e.y_max - e.y_min);
                sum += stretch(&map, x, y).area;
            }
        }
        let plane = (e.x_max - e.x_min) * (e.y_max - e.y_min);
        let globe = sum / f64::from(columns) / f64::from(rows) * plane;
        let sphere = 4.0 * std::f64::consts::PI;
        assert!((globe / sphere - 1.0).abs() < 1e-4, "{globe}");
    }

    /// One sample in the middle of each cell of the grid, so each has the same
    /// area of the plane, and a border ten times as fine.
    #[test]
    fn the_dense_samples_are_the_middle_of_every_cell() {
        let map = TetraRect::new();
        let e = map.extent();
        let dense = Samples::dense(&map);
        assert_eq!(dense.interior().len(), 460 * 265);
        assert_eq!(dense.border().len(), 4 * 4000);
        let at = |column: f64, row: f64| {
            let x = e.x_min + (column + 0.5) / 460.0 * (e.x_max - e.x_min);
            let y = e.y_min + (row + 0.5) / 265.0 * (e.y_max - e.y_min);
            (x, y)
        };
        let median = grid_median(&map);
        for (i, column, row) in [
            (0, 0.0, 0.0),
            (459, 459.0, 0.0),
            (460, 0.0, 1.0),
            (460 * 264 + 3, 3.0, 264.0),
        ] {
            let (x, y) = at(column, row);
            let s = stretch(&map, x, y);
            for (got, want) in dense.interior()[i].iter().zip(seen(&map, x, y)) {
                assert!((got - want).abs() < 1e-13, "{i}");
            }
            assert!((dense.globe()[i] - s.area / median).abs() < 1e-9, "{i}");
            assert!(
                (dense.excess()[i] - (s.anisotropy - 1.0)).abs() < 1e-9,
                "{i}"
            );
        }
    }

    #[test]
    fn the_middle_of_the_longest_run_of_the_least() {
        for (counts, want) in [
            (&[3, 1, 2][..], 1),
            (&[0, 0, 0], 1),
            (&[0, 0, 1, 0, 0, 0, 1], 4),
            // The first of equally long runs.
            (&[0, 0, 0, 1, 0, 0, 0], 1),
            (&[5, 4, 4, 9, 4], 1),
            (&[2, 0], 1),
            (&[7], 0),
        ] {
            assert_eq!(middle_of_least(counts), want, "{counts:?}");
        }
    }

    /// Where the wide border's samples lie, against the map itself in each
    /// slide: the long sides just inside, and the banks of the short one just
    /// inside the left and the right.
    #[test]
    fn the_wide_border_is_just_inside_the_frame() {
        let map = TetraRect::new();
        let row = 3.0_f64.sqrt() / 2.0;
        let framed = |slide: f64| {
            map.clone()
                .with_frame(Frame::Wide(Slide::new(slide).unwrap()))
        };
        let near = |got: &[f64; 3], want: [f64; 3]| {
            for axis in 0..3 {
                assert!((got[axis] - want[axis]).abs() < 1e-12, "{got:?} {want:?}");
            }
        };
        for (samples, long, short, slides) in [
            (Samples::new(&map), 400_u32, 100_u32, 16_u32),
            (Samples::dense(&map), 4000, 500, 256),
        ] {
            let wide = samples.wide.as_ref().unwrap();
            assert_eq!(wide.long.len(), 2 * long as usize);
            assert_eq!(wide.each, 2 * short as usize);
            assert_eq!(wide.short.len(), wide.each * slides as usize);
            let mid = |i: u32, n: u32| (f64::from(i) + 0.5) / f64::from(n);
            let still = framed(0.0);
            for i in [0, 7, long - 1] {
                let x = 2.0 * mid(i, long);
                near(&wide.long[i as usize], still.inverse(x, INSET).unwrap());
                near(
                    &wide.long[(long + i) as usize],
                    still.inverse(x, row - INSET).unwrap(),
                );
            }
            for k in [0, 1, slides - 1] {
                let slid = framed(f64::from(k) / f64::from(slides));
                let at = (k * 2 * short) as usize;
                for j in [0, 3, short - 1] {
                    let y = row * mid(j, short);
                    near(
                        &wide.short[at + j as usize],
                        slid.inverse(INSET, y).unwrap(),
                    );
                    near(
                        &wide.short[at + (short + j) as usize],
                        slid.inverse(2.0 - INSET, y).unwrap(),
                    );
                }
            }
        }
    }

    #[test]
    fn samples_of_one_map_are_alike() {
        let map = TetraRect::new();
        assert_eq!(Samples::new(&map), Samples::new(&map));
        assert_ne!(Samples::new(&map), Samples::classic(&map));
    }

    /// Land on the long sides, 4 of the border's `4 + sqrt(3)`, and on every
    /// bank of the short one but one slide's.
    #[test]
    fn the_wide_border_is_weighed_by_its_length() {
        let samples = Samples::new(&TetraRect::new());
        let wide = samples.wide.as_ref().unwrap();
        let bits = |v: &[f64; 3]| v.map(f64::to_bits);
        let set = |points: &[[f64; 3]]| points.iter().map(bits).collect::<HashSet<_>>();
        let never = |_| false;
        let long = set(&wide.long);
        let short = set(&wide.short);
        let fifth = set(&wide.short[5 * wide.each..6 * wide.each]);
        let share = 4.0 / (4.0 + 3.0_f64.sqrt());
        for (land, cut, slide) in [
            (&long, share, None),
            (&short, 1.0 - share, None),
            (&(&long | &(&short - &fifth)), share, Some(5.0_f64 / 16.0)),
        ] {
            let (got, at) = samples
                .wide_cut(|v| land.contains(&bits(v)), never)
                .unwrap();
            // The short side's land is at every slide alike in the second.
            assert!((got - cut).abs() < 1e-12, "{got} {cut}");
            if let Some(want) = slide {
                assert_eq!(at.get().to_bits(), want.to_bits());
            }
        }
        // Told it is enough, it gives the least there can be: the long sides.
        let asked = Cell::new(None);
        let got = samples.wide_cut(
            |_| true,
            |least| {
                asked.set(Some(least));
                true
            },
        );
        assert_eq!(got.unwrap().0.to_bits(), share.to_bits());
        assert_eq!(asked.get().unwrap().to_bits(), share.to_bits());
        let all = samples.wide_cut(|_| true, never).unwrap().0;
        assert!((all - 1.0).abs() < 1e-12);
        assert_eq!(
            Samples::classic(&TetraRect::new()).wide_cut(|_| true, never),
            None
        );
    }

    #[test]
    fn a_cell_is_centred() {
        let got = [0, 1].map(|i| centred(1.0, 9.0, i, 2).to_bits());
        assert_eq!(got, [3.0_f64, 7.0].map(f64::to_bits));
    }

    #[test]
    fn sizes_are_gross_only_beyond_the_limits() {
        for (scale, wrong) in [
            (0.6_f64.next_down(), true),
            (0.6, false),
            (1.0, false),
            (1.67, false),
            (1.67_f64.next_up(), true),
        ] {
            assert_eq!(grossly(scale), wrong, "{scale}");
        }
    }

    #[test]
    fn a_place_is_the_middle_of_its_share() {
        assert_eq!([0, 1, 2].map(|i| middle(i, 3, 9)), [1, 4, 7]);
        assert_eq!([0, 1].map(|i| middle(i, 2, 265)), [66, 198]);
    }

    #[test]
    fn the_median_area_is_the_grids() {
        let median = grid_median(&TetraRect::new());
        println!("{median:?}");
        assert!((GRID_MEDIAN - median).abs() < 1e-12, "{median:?}");
    }

    #[test]
    fn the_median_is_the_mean_of_the_two_middle_ones() {
        assert!((median_area(&mut [4.0, 1.0, 3.0, 9.0]) - 3.5).abs() < 1e-15);
        assert!((median_area(&mut [4.0, 1.0, 9.0]) - 4.0).abs() < 1e-15);
    }

    type Parts = (Vec<[f64; 3]>, Vec<[f64; 3]>, Vec<f64>, Vec<f64>, Vec<bool>);

    #[test]
    fn parts_must_fit_together() {
        let v = [0.0, 0.0, 1.0];
        let good = || {
            (
                vec![v],
                vec![v, v],
                vec![1.0, 2.0],
                vec![0.0, 0.5],
                vec![false, true],
            )
        };
        let make = |p: Parts| Samples::from_parts(p.0, p.1, p.2, p.3, p.4);
        let samples = make(good()).unwrap();
        assert_eq!(samples.border(), [v]);
        assert_eq!(samples.globe(), [1.0, 2.0]);
        assert_eq!(samples.excess(), [0.0, 0.5]);
        assert_eq!(samples.misscaled(), [false, true]);
        let bad: [fn(&mut Parts); 10] = [
            |p| p.0.clear(),
            |p| {
                p.1.clear();
                p.2.clear();
                p.3.clear();
                p.4.clear();
            },
            |p| p.2.truncate(1),
            |p| p.3.truncate(1),
            |p| p.4.truncate(1),
            |p| p.2[1] = 0.0,
            |p| p.2[1] = f64::INFINITY,
            |p| p.3[1] = -0.1,
            |p| p.3[1] = f64::NAN,
            |p| p.3[1] = f64::INFINITY,
        ];
        for (n, spoil) in bad.iter().enumerate() {
            let mut parts = good();
            spoil(&mut parts);
            assert_eq!(make(parts), Err(BadSamples), "{n}");
        }
        assert!(BadSamples.to_string().contains("samples"));
    }
}
