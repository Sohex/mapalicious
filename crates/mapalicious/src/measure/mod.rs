//! Judging a map by Goldberg and Gott's six measures, from "Flexion and
//! Skewness in Map Projections of the Earth" (2007, arXiv astro-ph/0608501):
//! isotropy, area, flexion, skewness, distances and boundary cuts. Less is
//! better in all six. The solver does not use them.
//!
//! Only the projection's inverse is needed, `V(x, y)`, the unit vector at a
//! plane point. Its first derivatives give the ellipse a small circle of the
//! globe becomes (the paper's eq. 53 and 54). For flexion and skewness, take
//! someone walking a great circle at unit speed and the plane curve they trace:
//! along the circle `V'' = -V`, which has no part along the globe, so
//!
//! ```text
//! dV/dx x'' + dV/dy y'' + d2V(x', y') has no part along dV/dx or dV/dy
//! ```
//!
//! and that gives the curve's acceleration from the second derivatives of `V`.
//! The part of it across the velocity, over the speed squared, is the flexion:
//! how fast the path on the map turns, radians for each radian walked. The part
//! along the velocity, over the speed squared, is the skewness.
//!
//! Two points of the paper's own definitions are read as its table has them.
//! Its eq. 57 takes the root mean square of `ln(d_map / d_globe)`, which would
//! depend on the scale the map is drawn at; the published numbers have the mean
//! taken off first, as the area's do. And its numbers come from 30,000 random
//! points, which leaves about 0.01 of noise, more for skewness, whose square
//! has no finite mean near a pole of a cylindrical map.
//!
//! The places are fixed ones, not random: the middles of an even grid over the
//! map, each counting for the area of the globe it shows, and for distances
//! pairs from a low-discrepancy sequence. So the answer is the same every time,
//! on any number of threads.

#[cfg(feature = "rayon")]
use rayon::prelude::*;

use crate::solve::lookup::Lookup;
use crate::{Cuts, Extent, LandMask, Orientation, Projection};

/// The half step of the central differences, as a share of the map's height.
/// Rounding swamps the second differences below this, and the step is felt
/// above it.
const STEP: f64 = 1e-5;

/// A place nearer the edge of the map than this many steps is passed over. Some
/// maps stretch without bound towards it, where differences over a step that
/// reaches as far as the edge does are no derivatives at all.
const CLEAR: f64 = 16.0;

/// The paper's six numbers for one map, or for the land on one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measures {
    /// Root mean square of `ln(a / b)`, `a` and `b` being the axes of the
    /// ellipse a small circle becomes. 0 if shapes are true everywhere.
    pub isotropy: f64,
    /// Standard deviation of `ln(a b)`. 0 if areas are to one scale.
    pub area: f64,
    /// Mean, over places and directions, of the turning of a great circle on
    /// the map for each radian along it.
    pub flexion: f64,
    /// Mean, likewise, of how fast its speed on the map changes, as a share of
    /// that speed, for each radian.
    pub skewness: f64,
    /// Standard deviation of `ln` of the distance on the map over that on the
    /// globe, for pairs of places.
    pub distance: f64,
    /// Over the whole globe, the length of the cuts over `4 pi`: how many cuts
    /// the shortest way between two places crosses, on average. For land, the
    /// length of cut on land over `4 pi` times the share of the globe that is
    /// land: the same, if the cuts crossed land as often as not.
    pub cuts: f64,
}

impl Measures {
    /// The equirectangular map's values as published, in the order of
    /// [`values`](Self::values).
    pub const EQUIRECTANGULAR: [f64; 6] = [0.51, 0.41, 0.64, 0.60, 0.449, 0.25];

    /// The six, in the paper's order.
    #[must_use]
    pub fn values(&self) -> [f64; 6] {
        [
            self.isotropy,
            self.area,
            self.flexion,
            self.skewness,
            self.distance,
            self.cuts,
        ]
    }

    /// The paper's single score (eq. 59): the sum of the squares of the six,
    /// each over the equirectangular map's published value.
    #[must_use]
    pub fn sum(&self) -> f64 {
        let each = self.values().into_iter().zip(Self::EQUIRECTANGULAR);
        each.map(|(value, usual)| (value / usual).powi(2)).sum()
    }
}

/// How finely a map is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detail {
    /// Rows of the grid of places; its columns keep the cells square.
    pub rows: u16,
    /// Directions at each place, evenly spread over half a turn.
    pub directions: u16,
    /// Pairs of places for distances.
    pub pairs: u32,
}

impl Default for Detail {
    /// Good to about 0.001 in every measure of the tetrahedral rectangle, and
    /// about as good for a map that is smooth up to its edge. One that stretches
    /// without bound there, as Lambert's azimuthal map of the whole globe does,
    /// can be out by a few percent in flexion and skewness.
    fn default() -> Self {
        Self {
            rows: 400,
            directions: 64,
            pairs: 1 << 20,
        }
    }
}

/// What one place of the map is like.
#[derive(Clone, Copy, Debug)]
struct Local {
    /// Area of the globe for each area of the plane.
    area: f64,
    /// `ln(a / b)`.
    isotropy: f64,
    /// `ln(a b)`.
    size: f64,
    flexion: f64,
    skewness: f64,
}

/// A place: its vector in the rest position, and what it is like, `area` being
/// the area of the globe that it stands for.
#[derive(Clone, Copy, Debug)]
struct Place {
    at: [f64; 3],
    local: Local,
}

/// Two places, how much the pair counts, and `ln` of the distance on the map
/// over that on the globe.
#[derive(Clone, Copy, Debug)]
struct Pair {
    ends: [[f64; 3]; 2],
    weight: f64,
    ratio: f64,
}

/// A projection looked over, ready to be measured.
#[derive(Clone, Debug)]
pub struct Survey {
    places: Vec<Place>,
    pairs: Vec<Pair>,
    /// The middle of each small piece of the cuts, and its length on the globe.
    cuts: Vec<([f64; 3], f64)>,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The angle between two unit vectors, good for any angle.
fn angle(a: [f64; 3], b: [f64; 3]) -> f64 {
    // The cross product is the sine's part, and the dot the cosine's: asked
    // for either alone, the angle loses digits where that one is flat.
    let ([a0, a1, a2], [b0, b1, b2]) = (a, b);
    let cross = [a1 * b2 - a2 * b1, a2 * b0 - a0 * b2, a0 * b1 - a1 * b0];
    dot(cross, cross).sqrt().atan2(dot(a, b))
}

/// `(sum of weight * value) / (sum of weight)` for each of several values.
#[derive(Clone, Copy, Debug)]
struct Mean<const N: usize> {
    weight: f64,
    sums: [f64; N],
}

impl<const N: usize> Mean<N> {
    fn new() -> Self {
        Self {
            weight: 0.0,
            sums: [0.0; N],
        }
    }

    fn add(&mut self, weight: f64, values: [f64; N]) {
        self.weight += weight;
        for (sum, value) in self.sums.iter_mut().zip(values) {
            *sum += weight * value;
        }
    }

    /// `None` if nothing was added.
    fn get(self) -> Option<[f64; N]> {
        (self.weight > 0.0).then(|| self.sums.map(|sum| sum / self.weight))
    }
}

/// The standard deviation from the mean of a value and of its square.
fn deviation(mean: f64, mean_square: f64) -> f64 {
    (mean_square - mean * mean).max(0.0).sqrt()
}

/// The map about one place: the vector there and its derivatives in the plane.
struct Jet {
    at: [f64; 3],
    x: [f64; 3],
    y: [f64; 3],
}

impl Jet {
    /// The metric `(E, F, G)` and its determinant, if the map is not folded
    /// flat there.
    fn metric(&self) -> Option<(f64, f64, f64, f64)> {
        let (e, f, g) = (
            dot(self.x, self.x),
            dot(self.x, self.y),
            dot(self.y, self.y),
        );
        let det = e * g - f * f;
        (det > 0.0).then_some((e, f, g, det))
    }
}

/// `(a - b) / by`.
fn slope(a: [f64; 3], b: [f64; 3], by: f64) -> [f64; 3] {
    std::array::from_fn(|i| (a[i] - b[i]) / by)
}

/// The first derivatives at a plane point, by central differences. `None` if
/// the point or one `h` from it is off the map.
fn jet(map: &dyn Projection, x: f64, y: f64, h: f64) -> Option<Jet> {
    Some(Jet {
        at: map.inverse(x, y)?,
        x: slope(map.inverse(x + h, y)?, map.inverse(x - h, y)?, 2.0 * h),
        y: slope(map.inverse(x, y + h)?, map.inverse(x, y - h)?, 2.0 * h),
    })
}

/// Whether the map goes on for [`CLEAR`] steps either way from a point.
fn clear(map: &dyn Projection, x: f64, y: f64, h: f64) -> bool {
    let far = CLEAR * h;
    [(x + far, y), (x - far, y), (x, y + far), (x, y - far)]
        .into_iter()
        .all(|(x, y)| map.inverse(x, y).is_some())
}

/// The `(cos, sin)` of `count` directions evenly spread over half a turn, which
/// is all there are: flexion and skewness are the same walking back.
fn directions(count: u16) -> Vec<(f64, f64)> {
    (0..count)
        .map(|k| {
            let turn = (f64::from(k) + 0.5) / f64::from(count) * std::f64::consts::PI;
            (turn.cos(), turn.sin())
        })
        .collect()
}

/// What the map is like at a plane point, and the vector there.
#[allow(clippy::many_single_char_names, reason = "the metric's usual names")]
fn local(
    map: &dyn Projection,
    x: f64,
    y: f64,
    h: f64,
    turns: &[(f64, f64)],
) -> Option<([f64; 3], Local)> {
    if !clear(map, x, y, h) {
        return None;
    }
    let jet = jet(map, x, y, h)?;
    let (e, f, g, det) = jet.metric()?;
    let (vx, vy, at) = (jet.x, jet.y, jet.at);

    // The second derivatives, of which only the parts along the globe matter.
    let second = |ahead: [f64; 3], behind: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|i| (ahead[i] - 2.0 * at[i] + behind[i]) / (h * h))
    };
    let xx = second(map.inverse(x + h, y)?, map.inverse(x - h, y)?);
    let yy = second(map.inverse(x, y + h)?, map.inverse(x, y - h)?);
    let (ne, nw) = (map.inverse(x + h, y + h)?, map.inverse(x - h, y + h)?);
    let (se, sw) = (map.inverse(x + h, y - h)?, map.inverse(x - h, y - h)?);
    let xy: [f64; 3] = std::array::from_fn(|i| (ne[i] - nw[i] - se[i] + sw[i]) / (4.0 * h * h));
    let along = |v: [f64; 3]| (dot(v, vx), dot(v, vy));
    let (xx, xy, yy) = (along(xx), along(xy), along(yy));

    let root = det.sqrt();
    let (mut flexion, mut skewness) = (0.0, 0.0);
    for &(cos, sin) in turns {
        // The velocity in the plane of a unit velocity on the globe, turned
        // from the x axis's image by the angle of (cos, sin).
        let p = (cos - sin * f / root) / e.sqrt();
        let q = sin * e.sqrt() / root;
        // The curve's acceleration (u, w): (E u + F w, F u + G w) = -a.
        let on = |xx: f64, xy: f64, yy: f64| p * p * xx + 2.0 * p * q * xy + q * q * yy;
        let (ax, ay) = (on(xx.0, xy.0, yy.0), on(xx.1, xy.1, yy.1));
        let u = (f * ay - g * ax) / det;
        let w = (f * ax - e * ay) / det;
        let speed = p * p + q * q;
        flexion += (p * w - q * u).abs() / speed;
        skewness += (p * u + q * w).abs() / speed;
    }
    #[allow(clippy::cast_precision_loss, reason = "a count of directions")]
    let each = 1.0 / turns.len() as f64;

    // The eigenvalues of the metric are the squares of the globe's lengths for
    // unit lengths of the plane, along the ellipse's axes. The smaller comes
    // from their product, which keeps its digits.
    let long = f64::midpoint(e, g) + ((e - g) / 2.0).hypot(f);
    let short = det / long;
    let here = Local {
        area: root,
        isotropy: 0.5 * (long / short).ln(),
        size: -0.5 * det.ln(),
        flexion: flexion * each,
        skewness: skewness * each,
    };
    Some((at, here))
}

/// The middle of part `index` of `count` equal parts from `from` to `to`.
fn centred(from: f64, to: f64, index: u32, count: u32) -> f64 {
    from + (f64::from(index) + 0.5) / f64::from(count) * (to - from)
}

/// Columns to go with `rows`, for cells as near square as whole numbers allow.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a map is not millions of times wider than tall"
)]
fn columns(extent: Extent, rows: u32) -> u32 {
    let aspect = (extent.x_max - extent.x_min) / (extent.y_max - extent.y_min);
    ((f64::from(rows) * aspect).round() as u32).max(1)
}

fn places_of(map: &dyn Projection, detail: Detail, h: f64) -> Vec<Place> {
    let e = map.extent();
    let rows = u32::from(detail.rows);
    let columns = columns(e, rows);
    let turns = directions(detail.directions);
    let cell = (e.x_max - e.x_min) / f64::from(columns) * (e.y_max - e.y_min) / f64::from(rows);
    let row = |row: u32| -> Vec<Place> {
        let y = centred(e.y_min, e.y_max, row, rows);
        (0..columns)
            .filter_map(|column| {
                let x = centred(e.x_min, e.x_max, column, columns);
                let (at, mut local) = local(map, x, y, h, &turns)?;
                local.area *= cell;
                Some(Place { at, local })
            })
            .collect()
    };
    #[cfg(feature = "rayon")]
    let each: Vec<Vec<Place>> = (0..rows).into_par_iter().map(row).collect();
    #[cfg(not(feature = "rayon"))]
    let each: Vec<Vec<Place>> = (0..rows).map(row).collect();
    each.concat()
}

/// Point `index` of Roberts' sequence in four dimensions, each from 0 to 1: the
/// multiples of the powers of the root of `x^5 = x + 1`, less their whole
/// parts. It fills the cube more evenly than random points do.
fn spread(index: u32) -> [f64; 4] {
    const ROOT: f64 = 1.167_303_978_261_418_7;
    std::array::from_fn(|axis| {
        let step = ROOT.powi(-1 - i32::try_from(axis).expect("four axes"));
        (0.5 + step * f64::from(index)).fract()
    })
}

#[allow(clippy::many_single_char_names, reason = "coordinates")]
fn pairs_of(map: &dyn Projection, count: u32, h: f64) -> Vec<Pair> {
    let e = map.extent();
    let pair = |index: u32| -> Option<Pair> {
        let [a, b, c, d] = spread(index);
        let point = |u: f64, v: f64| {
            (
                e.x_min + u * (e.x_max - e.x_min),
                e.y_min + v * (e.y_max - e.y_min),
            )
        };
        let [from, to] = [point(a, b), point(c, d)];
        let end = |(x, y): (f64, f64)| {
            if !clear(map, x, y, h) {
                return None;
            }
            let jet = jet(map, x, y, h)?;
            let (.., det) = jet.metric()?;
            Some((jet.at, det.sqrt()))
        };
        let (first, second) = (end(from)?, end(to)?);
        let ratio = ((to.0 - from.0).hypot(to.1 - from.1) / angle(first.0, second.0)).ln();
        // Not finite for two points that are one, on the plane or the globe.
        ratio.is_finite().then_some(Pair {
            ends: [first.0, second.0],
            weight: first.1 * second.1,
            ratio,
        })
    };
    #[cfg(feature = "rayon")]
    let each = (0..count).into_par_iter();
    #[cfg(not(feature = "rayon"))]
    let each = 0..count;
    each.filter_map(pair).collect()
}

/// Pieces that a line of a cut is measured in, or a little over: shared out
/// among the straight stretches between its corners.
const PIECES: u32 = 2000;

fn cuts_of(map: &dyn Cuts) -> Vec<([f64; 3], f64)> {
    let on = |(x, y): (f64, f64)| map.inverse(x, y).expect("a cut on the map");
    let mut out = Vec::new();
    for line in map.cuts() {
        let stretches = u32::try_from(line.len() - 1).expect("a line's corners");
        let pieces = PIECES.div_ceil(stretches);
        for ends in line.windows(2) {
            let (from, to) = (ends[0], ends[1]);
            // Exact all along a side that lies at one x or one y, so that a cut
            // along the edge of the map does not round off it.
            let at = |share: f64| {
                (
                    from.0 + (to.0 - from.0) * share,
                    from.1 + (to.1 - from.1) * share,
                )
            };
            for piece in 0..pieces {
                let edge = |i: u32| on(at(f64::from(i) / f64::from(pieces)));
                let middle = on(at(centred(0.0, 1.0, piece, pieces)));
                out.push((middle, angle(edge(piece), edge(piece + 1))));
            }
        }
    }
    out
}

impl Survey {
    /// Looks over a projection in the default [`Detail`], which takes about a
    /// second on one core.
    ///
    /// # Panics
    ///
    /// As [`with`](Self::with).
    #[must_use]
    pub fn new(map: &dyn Cuts) -> Self {
        Self::with(map, Detail::default())
    }

    /// Looks over a projection as finely as asked.
    ///
    /// # Panics
    ///
    /// If a corner or a piece of one of its cuts is not on the map.
    #[must_use]
    pub fn with(map: &dyn Cuts, detail: Detail) -> Self {
        let e = map.extent();
        let h = STEP * (e.y_max - e.y_min);
        Self {
            places: places_of(map, detail, h),
            pairs: pairs_of(map, detail.pairs, h),
            cuts: cuts_of(map),
        }
    }

    /// The measures over what `counts` of the globe, `share` of it, going by
    /// the places' vectors in the rest position. `None` if no place or no pair
    /// counts.
    fn over(&self, share: f64, counts: impl Fn([f64; 3]) -> bool) -> Option<Measures> {
        let mut places = Mean::<5>::new();
        for place in self.places.iter().filter(|p| counts(p.at)) {
            let l = place.local;
            places.add(
                l.area,
                [
                    l.isotropy * l.isotropy,
                    l.size,
                    l.size * l.size,
                    l.flexion,
                    l.skewness,
                ],
            );
        }
        let mut pairs = Mean::<2>::new();
        for pair in &self.pairs {
            if pair.ends.iter().all(|&end| counts(end)) {
                pairs.add(pair.weight, [pair.ratio, pair.ratio * pair.ratio]);
            }
        }
        let [isotropy, size, size_square, flexion, skewness] = places.get()?;
        let [ratio, ratio_square] = pairs.get()?;
        let torn = self.cuts.iter().filter(|c| counts(c.0));
        let cut: f64 = torn.map(|c| c.1).sum();
        Some(Measures {
            isotropy: isotropy.sqrt(),
            area: deviation(size, size_square),
            flexion,
            skewness,
            distance: deviation(ratio, ratio_square),
            cuts: cut / (4.0 * std::f64::consts::PI * share),
        })
    }

    /// The measures over the whole globe, which are the projection's own,
    /// however the globe is turned under it.
    ///
    /// # Panics
    ///
    /// If none of the grid's places, or none of the pairs, is on the map.
    #[must_use]
    pub fn globe(&self) -> Measures {
        self.over(1.0, |_| true).expect("a map with places on it")
    }

    /// The measures over the land of a mask, for each way of turning the globe:
    /// isotropy, area, flexion and skewness over the land by area, distances
    /// between pairs of places both on land, and the cuts on land. Area and
    /// distance are about the land's own mean, so that they say how unlike one
    /// another its parts are. `None` for an orientation that finds no land to
    /// measure.
    #[must_use]
    pub fn land(&self, mask: &LandMask, orientations: &[Orientation]) -> Vec<Option<Measures>> {
        let lookup = Lookup::new(mask);
        let share = mask.land_fraction();
        let one = |q: &Orientation| {
            let m = q.matrix();
            self.over(share, |v| lookup.is_land(m.map(|row| dot(row, v))))
        };
        #[cfg(feature = "rayon")]
        let each = orientations.par_iter();
        #[cfg(not(feature = "rayon"))]
        let each = orientations.iter();
        each.map(one).collect()
    }
}

#[cfg(test)]
mod tests;
