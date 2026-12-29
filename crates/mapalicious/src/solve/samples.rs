//! The places of the map that an orientation is judged by. They are fixed to
//! the map, so they are worked out once and only turned from then on.

use super::{Score, Solver};
use crate::tetra::{CLASSIC, CORNERS, ROW, WIDE, turned_over};
use crate::{Extent, Frame, Orientation, Slide, TetraRect};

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
/// How far from the two ends of the wide frame its slide keeps the land: one
/// of this many parts of a face side.
const END_PARTS: usize = 20;
/// How much more of the wide frame's border than the least may be land, at a
/// slide chosen for what is by its ends.
const SPARE: f64 = 0.005;
/// The globe's area shown on a piece of the map, against the median for as much
/// map, outside which the place is missized. So it is drawn over one over the
/// first times, or under one over the second times, as large as is usual.
pub const SCALES: (f64, f64) = (0.6, 1.67);
/// The sample points of a map at rest, as unit vectors, and for each one inside
/// what it counts for.
#[derive(Clone, Debug, PartialEq)]
pub struct Samples {
    border: Vec<[f64; 3]>,
    interior: Vec<[f64; 3]>,
    globe: Vec<f64>,
    excess: Vec<f64>,
    misscaled: Vec<bool>,
    /// The corner of the tetrahedron that each interior point is nearest.
    corner: Vec<u8>,
    /// What [`globe`](Self::globe) adds up to, land and sea, over the grossly
    /// missized places of each corner: the corner's zone. All of them are
    /// near their corner, and they are what a corner's land is a share of.
    zones: [f64; 4],
    /// The wide frame's border, if it can be searched for.
    wide: Option<WideBorder>,
    /// What tells which way up an answer in the classic frame is. Only the
    /// judge of a search has any.
    upright: Vec<Upright>,
}

/// A place of a frame, for telling which way up the land on it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Upright {
    /// The vector shown there, at rest.
    at: [f64; 3],
    /// The dot products of these with a tangent of the globe there are in
    /// proportion to its direction on the page, rightwards and upwards.
    right: [f64; 3],
    up: [f64; 3],
    /// What it stands for on the globe.
    area: f64,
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
    /// As [`Samples::upright`], for this frame at any slide: the map repeats
    /// after 2, so that every slide shows the same places the same way up.
    upright: Vec<Upright>,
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
            upright: Vec::new(),
            // The method by name will not do for every solver's lifetime.
            #[allow(clippy::redundant_closure_for_method_calls)]
            judge: Judge(|solver, q| solver.judge_wide(q)),
        }
    }
}

impl WideBorder {
    /// The share of the border that is land, with that many samples of the
    /// long sides and of one slide's banks on land.
    #[allow(clippy::cast_precision_loss, reason = "counts of samples")]
    fn share(&self, long: usize, short: usize) -> f64 {
        // The two long sides are 2 face sides each, and the two banks of the
        // short one `ROW` each.
        (2.0 * WIDE * long as f64 / self.long.len() as f64
            + 2.0 * ROW * short as f64 / self.each as f64)
            / (2.0 * (WIDE + ROW))
    }
}

/// Samples laid out as a shader takes them, in 32-bit floats.
#[derive(Clone, Debug, PartialEq)]
pub struct PackedSamples {
    /// Each border point's vector, and a zero.
    pub border: Vec<f32>,
    /// Each interior point's vector, and the area it stands for.
    pub interior: Vec<f32>,
    /// For each interior point its excess, and 0 unless it is missized: then
    /// 1, 2, 3 or 4 by the corner of the tetrahedron it is nearest.
    pub marks: Vec<f32>,
    /// The wide frame's long sides, as `border`. These four are empty or zero
    /// without the wide frame's border.
    pub sides: Vec<f32>,
    /// Both banks of its short side at each slide tried, a slide after
    /// another.
    pub banks: Vec<f32>,
    /// Points of `banks` to a slide.
    pub each: usize,
    /// One over the area of each corner's zone, as `interior` counts it, or 0
    /// for a zone with no samples.
    pub per_zone: [f32; 4],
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

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How fast the vector `shows` gives changes rightwards and upwards at a place
/// of the plane, from central differences.
fn slopes(shows: &dyn Fn(f64, f64) -> [f64; 3], x: f64, y: f64) -> [[f64; 3]; 2] {
    let slope = |a: [f64; 3], b: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|i| (a[i] - b[i]) / (2.0 * STEP))
    };
    [
        slope(shows(x + STEP, y), shows(x - STEP, y)),
        slope(shows(x, y + STEP), shows(x, y - STEP)),
    ]
}

/// The middles of a [`PICK`] grid over a frame, which `shows` draws. It is the
/// same grid turned over, so that a map and the same upside down are judged
/// alike.
#[allow(clippy::many_single_char_names, reason = "the metric's usual names")]
fn uprights(frame: Extent, shows: &dyn Fn(f64, f64) -> [f64; 3]) -> Vec<Upright> {
    (0..PICK.1)
        .flat_map(|row| (0..PICK.0).map(move |column| (column, row)))
        .map(|(column, row)| {
            let x = centred(frame.x_min, frame.x_max, column, PICK.0);
            let y = centred(frame.y_min, frame.y_max, row, PICK.1);
            let [dx, dy] = slopes(shows, x, y);
            let (e, f, g) = (dot(dx, dx), dot(dx, dy), dot(dy, dy));
            // The inverse of the metric, without the division, which changes no
            // direction.
            Upright {
                at: shows(x, y),
                right: std::array::from_fn(|i| g * dx[i] - f * dy[i]),
                up: std::array::from_fn(|i| e * dy[i] - f * dx[i]),
                area: (e * g - f * f).max(0.0).sqrt(),
            }
        })
        .collect()
}

/// The mean over the land, by area of the globe, of the cosine between the
/// page's up and the way north on the page, with the globe turned by `m`: from
/// 1, all upright, to -1. 0 with no land at any place.
fn lean(places: &[Upright], m: &[[f64; 3]; 3], is_land: impl Fn([f64; 3]) -> bool) -> f64 {
    let (mut land, mut sum) = (0.0, 0.0);
    for place in places {
        if !is_land(m.map(|row| dot(row, place.at))) {
            continue;
        }
        // The way north is the polar axis, turned back into the rest position:
        // the matrix's second row. What of it points out of the globe has no
        // part in either dot product.
        let (x, y) = (dot(place.right, m[1]), dot(place.up, m[1]));
        let length = (x * x + y * y).sqrt();
        land += place.area;
        // At a pole there is no north, and the place counts as level.
        if length > 0.0 {
            sum += place.area * y / length;
        }
    }
    if land > 0.0 { sum / land } else { 0.0 }
}

/// How far south of level the land has to lean before it is turned over, so that
/// a tie, which rounding would decide, leaves the answer as it was found.
const LEVEL: f64 = 1e-9;

impl Solver<'_> {
    /// The wide frame's slide for `q` that keeps land away from its ends, and
    /// the share of the border on land there: see
    /// [`Samples::clear_slide`], with `most` of it on land allowed.
    pub(super) fn clear_slide(&self, q: Orientation, most: f64) -> Option<(f64, Slide)> {
        let m = q.matrix();
        self.samples
            .clear_slide(|&v| self.at(m.map(|row| dot(row, v))), most)
    }

    /// Of an answer and the same upside down, the one with north more nearly up
    /// over the land, and the answer itself if they are alike or the samples
    /// are not a judge's.
    pub(super) fn right_way_up(&self, q: Orientation, frame: Frame) -> (Orientation, Frame) {
        let places = match frame {
            Frame::Classic => &self.samples.upright[..],
            Frame::Wide(_) => (self.samples.wide.as_ref()).map_or(&[][..], |w| &w.upright),
        };
        if lean(places, &q.matrix(), |v| self.at(v)) < -LEVEL {
            turned_over(q, frame)
        } else {
            (q, frame)
        }
    }
}

/// From central differences, as the Python measures it.
#[allow(clippy::many_single_char_names, reason = "the metric's usual names")]
fn stretch(map: &TetraRect, x: f64, y: f64) -> Stretch {
    let [dx, dy] = slopes(&|x, y| seen(map, x, y), x, y);
    let (e, f, g) = (dot(dx, dx), dot(dx, dy), dot(dy, dy));
    let trace = e + g;
    let det = (e * g - f * f).max(1e-30);
    let disc = (trace * trace / 4.0 - det).max(0.0).sqrt();
    Stretch {
        anisotropy: ((trace / 2.0 + disc) / (trace / 2.0 - disc).max(1e-30)).sqrt(),
        area: det.sqrt(),
    }
}

/// Which of the tetrahedron's [`CORNERS`] a vector of the map at rest is
/// nearest.
fn nearest_corner(v: [f64; 3]) -> u8 {
    (1..4).fold(0, |best, i| {
        if dot(v, CORNERS[usize::from(i)]) > dot(v, CORNERS[usize::from(best)]) {
            i
        } else {
            best
        }
    })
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
        let mut wide = WideBorder::new(map, DENSE_WIDE_PARTS);
        let frame = Extent {
            x_max: WIDE,
            y_max: ROW,
            ..CLASSIC
        };
        wide.upright = uprights(frame, &|x, y| map.slid(0.0, x, y));
        samples.wide = Some(wide);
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
        let mut samples = Self::interior_of(map, border, &points, GRID_MEDIAN);
        samples.upright = uprights(CLASSIC, &|x, y| seen(map, x, y));
        samples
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
            corner: Vec::with_capacity(points.len()),
            zones: [0.0; 4],
            wide: None,
            upright: Vec::new(),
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
        samples.by_corner();
        samples
    }

    /// Works out the corners and their zones from the interior.
    fn by_corner(&mut self) {
        self.corner = self.interior.iter().map(|&v| nearest_corner(v)).collect();
        self.zones = [0.0; 4];
        let places = self
            .corner
            .iter()
            .zip(self.misscaled.iter().zip(&self.globe));
        for (&corner, (&wrong, &globe)) in places {
            if wrong {
                self.zones[usize::from(corner)] += globe;
            }
        }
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
        let mut samples = Self {
            border,
            interior,
            globe,
            excess,
            misscaled,
            corner: Vec::new(),
            zones: [0.0; 4],
            wide: None,
            upright: Vec::new(),
        };
        samples.by_corner();
        Ok(samples)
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
            per_zone: (self.zones).map(|a| if a > 0.0 { a.recip() as f32 } else { 0.0 }),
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
                .zip(self.misscaled.iter().zip(&self.corner))
                .flat_map(|(&e, (&m, &corner))| {
                    let wrong = if m { 1 + corner } else { 0 };
                    [e as f32, f32::from(wrong)]
                })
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
        let share = |long, short| wide.share(long, short);
        let long = count(&wide.long);
        if enough(share(long, 0)) {
            return Some((share(long, 0), Slide::default()));
        }
        let counts: Vec<usize> = wide.short.chunks(wide.each).map(count).collect();
        let at = middle_of_least(&counts);
        let slide = Slide::new(at as f64 / counts.len() as f64).expect("less than 1");
        Some((share(long, counts[at]), slide))
    }

    /// Of the wide frame's slides, all the way round, those that are land on at
    /// most [`SPARE`] more of the border than the least is, and on no more than
    /// `most` of it unless the least is over that: of these, the one with the
    /// least land within one [`END_PARTS`]th of a side of the two ends, the
    /// middle of the longest run of equals. The land there is that of the
    /// short sides of the slides that close by. Returns the slide's share of
    /// the border on land, and the slide. `None` without a wide border.
    #[allow(clippy::cast_precision_loss, reason = "counts of samples")]
    fn clear_slide(&self, is_land: impl Fn(&[f64; 3]) -> bool, most: f64) -> Option<(f64, Slide)> {
        let wide = self.wide.as_ref()?;
        // Slides to 1. One of 1 more shows what a half turn of the globe about
        // its third axis would, so these samples do for the whole way round.
        let half = wide.short.len() / wide.each;
        let all = 2 * half;
        let count = |points: &[[f64; 3]], turned: bool| {
            let by = if turned { -1.0 } else { 1.0 };
            let land = |&&[x, y, z]: &&[f64; 3]| is_land(&[by * x, by * y, z]);
            points.iter().filter(land).count()
        };
        // The long sides show the same places at any slide.
        let long = count(&wide.long, false);
        let short: Vec<usize> = (0..all)
            .map(|k| count(&wide.short[k % half * wide.each..][..wide.each], k >= half))
            .collect();
        let cuts: Vec<f64> = short.iter().map(|&s| wide.share(long, s)).collect();

        let least = cuts.iter().copied().fold(f64::INFINITY, f64::min);
        let allowed = (least + SPARE).min(most.max(least));
        // Slides to each side of one that are close by.
        let reach = (half + END_PARTS / 2) / END_PARTS;
        let near: Vec<usize> = (cuts.iter().enumerate())
            .map(|(slide, &cut)| {
                if cut > allowed {
                    return usize::MAX;
                }
                let first = all + slide - reach;
                (first..=first + 2 * reach).map(|k| short[k % all]).sum()
            })
            .collect();
        let at = middle_of_least(&near);
        let slide = Slide::new(at as f64 / half as f64).expect("less than 2");
        Some((cuts[at], slide))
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

    /// For each interior point, the corner of the tetrahedron it is nearest.
    pub(super) fn corner(&self) -> &[u8] {
        &self.corner
    }

    /// The area of each corner's zone, as [`globe`](Self::globe) counts it.
    pub(super) fn zones(&self) -> [f64; 4] {
        self.zones
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "these results are exact")]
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
        // The first is nearest the fourth corner.
        let samples = Samples::from_parts(
            vec![[1.0, 2.0, 3.0]],
            vec![[-4.0, -5.0, 6.0], [7.0, 8.0, 9.0]],
            vec![10.0, 11.0],
            vec![0.5, 0.25],
            vec![true, false],
        )
        .unwrap();
        let want = PackedSamples {
            border: vec![1.0, 2.0, 3.0, 0.0],
            interior: vec![-4.0, -5.0, 6.0, 10.0, 7.0, 8.0, 9.0, 11.0],
            marks: vec![0.5, 4.0, 0.25, 0.0],
            sides: vec![],
            banks: vec![],
            each: 0,
            long_share: 0.0,
            // The fourth corner's zone is the first sample alone, which stands
            // for 10, and the others have none.
            per_zone: [0.0, 0.0, 0.0, 0.1],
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

    /// What a corner's share rests on: every missized place is too
    /// big there, not too small, and within 15 degrees of a corner, so the four
    /// zones are apart. Each is one region round its corner: it holds the
    /// corner, and every place of it joins the corner through others of it. A
    /// new face mesh may break this.
    ///
    /// The measure counts a place too small as much as one too large, but a
    /// zone is one region round its corner only while nowhere is drawn too
    /// small: a new face mesh must keep that, or the zones have to be found
    /// some other way.
    #[test]
    fn each_corner_has_one_zone_round_it() {
        let samples = Samples::dense(&TetraRect::new());
        let third = 1.0 / 3.0_f64.sqrt();
        // How large the map draws a place, against the median: one over what
        // it stands for. The smallest is well above the lower cutoff.
        let smallest = samples
            .globe()
            .iter()
            .map(|&s| s.recip())
            .fold(1.0, f64::min);
        assert!((0.8..0.86).contains(&smallest), "{smallest}");
        assert!(smallest > SCALES.1.recip(), "{smallest}");
        let mut zones = [(); 4].map(|()| Vec::new());
        for ((v, &scale), (&wrong, &corner)) in samples
            .interior()
            .iter()
            .zip(samples.globe())
            .zip(samples.misscaled().iter().zip(samples.corner()))
        {
            if wrong {
                // Little of the globe on much paper.
                assert!(scale < 0.6, "{scale}");
                zones[usize::from(corner)].push(*v);
            }
        }
        // Neighbouring places of the dense grid are far closer than this.
        let near = 1.5_f64.to_radians().cos();
        for (corner, mut left) in zones.into_iter().enumerate() {
            let middle = CORNERS[corner].map(|c| c * third);
            let off = |v: &[f64; 3]| dot(*v, middle).min(1.0).acos().to_degrees();
            let furthest = left.iter().map(off).fold(0.0, f64::max);
            assert!((10.0..15.0).contains(&furthest), "{furthest}");
            // From the corner outwards, through every place that joins.
            let mut joined = vec![middle];
            while let Some(from) = joined.pop() {
                left.retain(|&v| {
                    let joins = dot(v, from) > near;
                    if joins {
                        joined.push(v);
                    }
                    !joins
                });
            }
            assert!(left.is_empty(), "{corner}: {} apart", left.len());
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

    /// The identity: north is (0, 1, 0).
    const LEVEL_GLOBE: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    /// A place at `at` where north is `(x, y)` on the page.
    fn place(at: [f64; 3], x: f64, y: f64, area: f64) -> Upright {
        Upright {
            at,
            right: [0.0, x, 0.0],
            up: [0.0, y, 0.0],
            area,
        }
    }

    #[test]
    fn the_lean_is_the_mean_cosine_over_the_land_by_area() {
        let (land, sea) = ([0.0, 0.0, 1.0], [0.0, 0.0, -1.0]);
        let is_land = |v: [f64; 3]| v[2] > 0.0;
        let of = |places: &[Upright]| lean(places, &LEVEL_GLOBE, is_land);
        // Up, down, sideways, and at 3 in 5.
        assert_eq!(of(&[place(land, 0.0, 2.0, 1.0)]), 1.0);
        assert_eq!(of(&[place(land, 0.0, -0.5, 1.0)]), -1.0);
        assert_eq!(of(&[place(land, 7.0, 0.0, 1.0)]), 0.0);
        assert!((of(&[place(land, 4.0, 3.0, 1.0)]) - 0.6).abs() < 1e-15);
        let mixed = [
            place(land, 0.0, 1.0, 3.0),
            place(land, 0.0, -1.0, 1.0),
            place(sea, 0.0, -1.0, 100.0),
        ];
        assert_eq!(of(&mixed), 0.5);
        // A pole has no north, and counts as level.
        let pole = [place(land, 0.0, 0.0, 1.0), place(land, 0.0, 1.0, 1.0)];
        assert_eq!(of(&pole), 0.5);
        assert_eq!(of(&[place(sea, 0.0, 1.0, 1.0)]), 0.0);
    }

    /// The globe is turned under the places: a quarter turn about z takes what
    /// is at x to y, and the pole to -x.
    #[test]
    fn the_lean_is_of_the_globe_as_turned() {
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let m = Orientation::new(half, 0.0, 0.0, half).unwrap().matrix();
        let at_x = Upright {
            at: [1.0, 0.0, 0.0],
            right: [0.0; 3],
            // North, turned back into the rest position, is +x.
            up: [1.0, 0.0, 0.0],
            area: 1.0,
        };
        let is_land = |v: [f64; 3]| v[1] > 0.5;
        assert!((lean(&[at_x], &m, is_land) - 1.0).abs() < 1e-15);
    }

    /// The direction the dot products give is north's: a step that way on the
    /// page goes due north on the globe, in both frames. Away from the folds,
    /// where the map's direction jumps.
    #[allow(clippy::many_single_char_names, reason = "coordinates")]
    #[test]
    fn a_step_the_way_north_on_the_page_goes_north() {
        let map = TetraRect::new();
        let samples = Samples::dense(&map);
        let wide = samples.wide.as_ref().unwrap();
        let frame = Frame::Wide(Slide::default());
        let q = Orientation::new(0.3, -0.5, 0.7, 0.2).unwrap();
        let m = q.matrix();
        for (places, map, height) in [
            (&samples.upright, map.clone(), 1.0),
            (&wide.upright, map.clone().with_frame(frame), ROW),
        ] {
            assert_eq!(places.len(), usize::from(PICK.0) * usize::from(PICK.1));
            let width = crate::Projection::extent(&map).x_max;
            let (mut close, mut all) = (0, 0);
            for (i, place) in places.iter().enumerate() {
                let column = u16::try_from(i % usize::from(PICK.0)).unwrap();
                let row = u16::try_from(i / usize::from(PICK.0)).unwrap();
                let x = centred(0.0, width, column, PICK.0);
                let y = centred(0.0, height, row, PICK.1);
                let at = |x, y| crate::Projection::inverse(&map, x, y).unwrap();
                assert_eq!(place.at, at(x, y));
                let (right, up) = (dot(place.right, m[1]), dot(place.up, m[1]));
                let step = 1e-6 / right.hypot(up);
                let moved = q.rotate(at(x + right * step, y + up * step));
                let from = q.rotate(place.at);
                let towards: [f64; 3] = std::array::from_fn(|k| moved[k] - from[k]);
                // North there: the polar axis less its part out of the globe.
                let north: [f64; 3] =
                    std::array::from_fn(|k| f64::from(u8::from(k == 1)) - from[1] * from[k]);
                let cos = dot(towards, north) / (dot(towards, towards) * dot(north, north)).sqrt();
                all += 1;
                close += u32::from(cos > 0.999);
                // What it stands for is the parallelogram on the globe of a
                // unit step right and one up.
                let along = |dx: f64, dy: f64| -> [f64; 3] {
                    let (a, b) = (at(x + dx, y + dy), at(x - dx, y - dy));
                    std::array::from_fn(|k| (a[k] - b[k]) / 2e-5)
                };
                let (a, b) = (along(1e-5, 0.0), along(0.0, 1e-5));
                let cross: [f64; 3] = std::array::from_fn(|k| {
                    a[(k + 1) % 3] * b[(k + 2) % 3] - a[(k + 2) % 3] * b[(k + 1) % 3]
                });
                let area = dot(cross, cross).sqrt();
                assert!(
                    (place.area - area).abs() < 1e-3 * area,
                    "{} {area}",
                    place.area
                );
            }
            assert!(f64::from(close) > 0.97 * f64::from(all), "{close} of {all}");
        }
    }

    /// Land only round one place: whichever way up the answer was, the way
    /// north there comes out pointing up the page.
    #[allow(clippy::many_single_char_names, reason = "coordinates")]
    #[test]
    fn the_answer_is_turned_so_that_north_is_up_on_the_land() {
        let map = TetraRect::new();
        let samples = Samples::dense(&map);
        let cap = |at: [f64; 3]| {
            let land: Vec<bool> = (0..360 * 180)
                .map(|i| {
                    let lon = f64::from(i % 360) - 179.5;
                    let lat = 89.5 - f64::from(i / 360);
                    dot(crate::vector_from_lonlat(lon, lat), at) > 0.98
                })
                .collect();
            crate::LandMask::from_bools(360, 180, &land).unwrap()
        };
        let slide = Slide::new(0.3125).unwrap();
        let mut turned = [0, 0];
        for (i, frame) in [Frame::Classic, Frame::Wide(slide)].into_iter().enumerate() {
            let map = map.clone().with_frame(frame);
            let e = crate::Projection::extent(&map);
            // A place of the page well inside a face.
            let (x, y) = (0.37 * e.x_max, 0.3 * e.y_max);
            for k in 0..24 {
                let t = f64::from(k);
                let q = Orientation::new((t * 0.7).cos(), (t * 1.9).sin(), (t * 1.3).cos(), 0.4)
                    .unwrap();
                let shown = |x, y| q.rotate(crate::Projection::inverse(&map, x, y).unwrap());
                let centre = shown(x, y);
                // How much higher in latitude a step up the page is, against a
                // step across it.
                let lat = |v: [f64; 3]| v[1].asin();
                let up = lat(shown(x, y + 1e-4)) - lat(shown(x, y - 1e-4));
                let across = lat(shown(x + 1e-4, y)) - lat(shown(x - 1e-4, y));
                // Where north is near level or the place near a pole, the
                // answer is not obvious.
                if up.abs() < 2.0 * across.abs() || centre[1].abs() > 0.8 {
                    continue;
                }
                let mask = cap(centre);
                let solver = Solver::new(&mask, &samples).unwrap();
                let got = solver.right_way_up(q, frame);
                let want = if up > 0.0 {
                    turned[0] += 1;
                    (q, frame)
                } else {
                    turned[1] += 1;
                    turned_over(q, frame)
                };
                assert_eq!(got, want, "{i} {k}");
                assert_eq!(solver.right_way_up(got.0, got.1), got);
            }
        }
        assert!(turned[0] > 3 && turned[1] > 3, "{turned:?}");
    }

    #[test]
    fn a_tie_or_samples_of_no_judge_leave_the_answer_as_it_is() {
        let map = TetraRect::new();
        let land: Vec<bool> = (0..8).map(|i| i < 4).collect();
        let mask = crate::LandMask::from_bools(4, 2, &land).unwrap();
        let mut samples = Samples::classic(&map);
        // South up, which a judge would turn over.
        let q = Orientation::new(0.0, 0.0, 0.0, 1.0).unwrap();
        for samples in [&samples, &Samples::new(&map)] {
            let solver = Solver::new(&mask, samples).unwrap();
            assert_eq!(solver.right_way_up(q, Frame::Classic), (q, Frame::Classic));
            let wide = Frame::Wide(Slide::default());
            assert_eq!(solver.right_way_up(q, wide), (q, wide));
        }
        // Level but for rounding, either side.
        let north = [0.0, 1.0, 0.0];
        for (y, turns) in [(0.0, false), (-1e-12, false), (-1e-6, true), (1e-6, false)] {
            samples.upright = vec![place(north, 1.0, y, 1.0)];
            let solver = Solver::new(&mask, &samples).unwrap();
            let got = solver.right_way_up(Orientation::IDENTITY, Frame::Classic);
            assert_eq!(got.0 != Orientation::IDENTITY, turns, "{y}");
        }
    }

    /// The dense samples and a mask of blocks for the tests of the slide.
    fn blocks() -> (TetraRect, Samples, crate::LandMask) {
        let map = TetraRect::new();
        let samples = Samples::dense(&map);
        let land: Vec<bool> = (0..96 * 48)
            .map(|i| (i % 96 / 7 + i / 96 / 5) % 3 == 0)
            .collect();
        let mask = crate::LandMask::from_bools(96, 48, &land).unwrap();
        (map, samples, mask)
    }

    /// The angles the slides are told apart by: `map`'s wide frame at `slide`,
    /// turned by `q`, at places all over the page.
    fn picture(map: &TetraRect, q: Orientation, slide: Slide) -> Vec<[f64; 3]> {
        let m = q.matrix();
        (0..20)
            .flat_map(|i| (0..10).map(move |j| (i, j)))
            .map(|(i, j)| {
                let x = centred(0.0, WIDE, i, 20);
                let v = map.slid(slide.get(), x, centred(0.0, ROW, j, 10));
                m.map(|row| dot(row, v))
            })
            .collect()
    }

    /// The slide rule against every slide counted afresh from the map: the
    /// border, and columns of places within a twentieth of a side of the ends.
    #[test]
    fn the_slide_keeps_land_from_the_ends() {
        let (map, samples, mask) = blocks();
        let solver = Solver::new(&mask, &samples).unwrap();
        for q in [
            (0.3, -0.5, 0.7, 0.2),
            (0.9, 0.1, -0.2, 0.4),
            (0.1, 0.8, 0.5, -0.3),
        ] {
            let q = Orientation::new(q.0, q.1, q.2, q.3).unwrap();
            let m = q.matrix();
            let land = |slide: f64, x: f64, y: f64| {
                f64::from(u8::from(
                    solver.at(m.map(|row| dot(row, map.slid(slide, x, y)))),
                ))
            };
            let cut = |slide: f64| {
                let long: f64 = (0..1000)
                    .map(|i| {
                        let x = centred(0.0, WIDE, i, 1000);
                        land(slide, x, INSET) + land(slide, x, ROW - INSET)
                    })
                    .sum();
                let short: f64 = (0..500)
                    .map(|j| {
                        let y = centred(0.0, ROW, j, 500);
                        land(slide, INSET, y) + land(slide, -INSET, y)
                    })
                    .sum();
                (long / 1000.0 * WIDE + short / 500.0 * ROW) / (2.0 * (WIDE + ROW))
            };
            let near = |slide: f64| -> f64 {
                (0..26)
                    .flat_map(|i| (0..50).map(move |j| (i, j)))
                    .map(|(i, j)| {
                        let x = centred(-13.0 / 256.0, 13.0 / 256.0, i, 26);
                        land(slide, x, centred(0.0, ROW, j, 50))
                    })
                    .sum::<f64>()
                    / 1300.0
            };
            let each: Vec<(f64, f64)> = (0..512)
                .map(|k| f64::from(k) / 256.0)
                .map(|slide| (cut(slide), near(slide)))
                .collect();
            let least = each.iter().map(|e| e.0).fold(f64::INFINITY, f64::min);

            let (share, slide) = solver.clear_slide(q, 1.0).unwrap();
            assert!((share - cut(slide.get())).abs() < 2e-3, "{share} {slide:?}");
            assert!(share <= least + SPARE + 2e-3, "{share} {least}");
            // Clearly eligible slides have at least as much by their ends.
            let best = (each.iter().filter(|e| e.0 <= least + SPARE - 2e-3))
                .map(|e| e.1)
                .fold(f64::INFINITY, f64::min);
            assert!(
                near(slide.get()) <= best + 0.01,
                "{} {best}",
                near(slide.get())
            );

            // A limit under the least cut counts for nothing but the least.
            let (held, _) = solver.clear_slide(q, 0.0).unwrap();
            assert!(held <= least + 2e-3 && held <= share, "{held} {least}");
        }
    }

    /// An orientation and the same after a half turn that only slides the wide
    /// frame have the same slides between them, and so the same picture.
    #[test]
    fn a_slide_apart_comes_out_the_same() {
        let (map, samples, mask) = blocks();
        let solver = Solver::new(&mask, &samples).unwrap();
        let z = Orientation::new(0.0, 0.0, 0.0, 1.0).unwrap();
        for q in [
            (0.3, -0.5, 0.7, 0.2),
            (0.9, 0.1, -0.2, 0.4),
            (0.1, 0.8, 0.5, -0.3),
        ] {
            let q = Orientation::new(q.0, q.1, q.2, q.3).unwrap();
            // The half turn is what a slide of 1 is.
            let one = Slide::new(1.0).unwrap();
            let none = Slide::default();
            for (a, b) in picture(&map, q, one)
                .iter()
                .zip(picture(&map, z.then(q), none))
            {
                assert!(dot(*a, b) > 1.0 - 1e-12);
            }
            let settled = |q: Orientation| {
                let (_, slide) = solver.clear_slide(q, 1.0).unwrap();
                let (q, frame) = solver.right_way_up(q, Frame::Wide(slide));
                let Frame::Wide(slide) = frame else {
                    panic!("still wide")
                };
                picture(&map, q, slide)
            };
            for (a, b) in settled(q).iter().zip(settled(z.then(q))) {
                assert!(dot(*a, b) > 1.0 - 1e-4);
            }
        }
    }

    /// Turning an answer over shows the same places on the border and inside,
    /// so a judge finds it as good. At the turned slide the wide frame's cut is
    /// the same, and there may be a better slide yet.
    #[test]
    fn upside_down_scores_the_same() {
        let map = TetraRect::new();
        let samples = Samples::dense(&map);
        let land: Vec<bool> = (0..96 * 48)
            .map(|i| (i % 96 / 7 + i / 96 / 5) % 3 == 0)
            .collect();
        let mask = crate::LandMask::from_bools(96, 48, &land).unwrap();
        let solver = Solver::new(&mask, &samples).unwrap();
        let q = Orientation::new(0.3, -0.5, 0.7, 0.2).unwrap();
        let (over, _) = turned_over(q, Frame::Classic);
        let (a, b) = (solver.score(q), solver.score(over));
        assert!((a.cut - b.cut).abs() < 1e-3, "{a:?} {b:?}");
        assert!((a.shape_excess - b.shape_excess).abs() < 1e-3);
        assert!((a.misscaled - b.misscaled).abs() < 1e-3);
        let (a, slide) = solver.score_wide(q).unwrap();
        let (over, turned) = turned_over(q, Frame::Wide(slide));
        let (b, best) = solver.score_wide(over).unwrap();
        assert!(b.cut <= a.cut + 1e-3, "{a:?} {b:?} {best:?} {turned:?}");
    }

    /// The search's answer is what a judge with nothing to tell the way up by
    /// would give, or that turned over: the same winner, score and tier.
    #[test]
    fn solving_turns_the_winner_over_and_changes_nothing_else() {
        let map = TetraRect::new();
        let samples = Samples::new(&map);
        let judge = Samples::dense(&map);
        let mut blind = judge.clone();
        blind.upright = Vec::new();
        blind.wide.as_mut().unwrap().upright = Vec::new();
        let land: Vec<bool> = (0..96 * 48)
            .map(|i| (i % 96 / 7 + i / 96 / 5) % 3 == 0)
            .collect();
        let mask = crate::LandMask::from_bools(96, 48, &land).unwrap();
        let solver = Solver::new(&mask, &samples).unwrap();
        let told = Solver::new(&mask, &judge).unwrap();
        let (mut turned, mut kept) = (0, 0);
        let priorities = [crate::Priority::Shapes, crate::Priority::Cuts];
        for (seed, priority) in (0..10).flat_map(|seed| priorities.map(|p| (seed, p))) {
            let options = crate::SearchOptions {
                seed,
                priority,
                trials: 100,
                keep: 2,
                steps: vec![0.05],
                tries: 8,
                ..crate::SearchOptions::default()
            };
            let as_found = solver.solve(options.clone(), &blind, |_| {}).unwrap();
            let got = solver.solve(options, &judge, |_| {}).unwrap();
            assert_eq!(
                (got.score, got.tier, got.max_missized),
                (as_found.score, as_found.tier, as_found.max_missized)
            );
            let want = told.right_way_up(as_found.orientation, as_found.frame);
            assert_eq!((got.orientation, got.frame), want);
            if got.orientation == as_found.orientation {
                kept += 1;
            } else {
                turned += 1;
            }
        }
        assert!(turned > 0 && kept > 0, "{turned} {kept}");
    }
}
