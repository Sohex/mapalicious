//! The Dymaxion's search: the attitudes of the icosahedron whose 30 sides lie
//! most over the sea are kept, a net is chosen for each, and the best of those
//! is taken. The scores are the Python's; the random numbers are not.
//!
//! Three things are done that the Python does not do, which together tear less
//! land on every test world: more attitudes are kept, each is then turned a
//! little at a time to tear less along its own net's torn sides, and the last
//! choice between them counts a long page against a net, as the choice of the
//! net does.
//!
//! Which net is best for an attitude: the sides are taken into the tree most
//! land first, so that land stays joined, which alone gives a net that sprawls.
//! So the order is jittered, the nets of many orders are laid out, and the one
//! that tears least land, fills its box best and is not too long is kept.

use std::f64::consts::PI;

#[cfg(feature = "rayon")]
use rayon::prelude::*;

use super::SolveError;
use super::random::{Purpose, Rng};
use crate::projections::dymaxion::{FACES, Layout, shared, side, turned, unfold, vertices};
use crate::{DymaxionNet, LandMask, Orientation, lonlat_from_vector};

/// Places a side of an attitude is looked at in, and a side of a net's face
/// pair, ends included.
const EDGE_SAMPLES: u32 = 90;
const PAIR_SAMPLES: u32 = 200;
/// The turn tried by the first step of a round, as the standard deviation added
/// to each part of a quaternion, and the share of it that the last comes to.
const FIRST_STEP: f64 = 0.05;
const LAST_STEP: f64 = 0.04;
/// Turns of a net tried for the tightest box, over half a turn.
const TURNS: u32 = 90;
/// Sizes this close are one, so that rounding does not choose among turns of a
/// net that are as good as each other.
const LEVEL: f64 = 1.0 + 1e-9;

/// How hard to search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DymaxionOptions {
    /// Which random numbers: the same seed gives the same answer.
    pub seed: u64,
    /// Random attitudes to try.
    pub trials: u32,
    /// How many of the best of them to find nets for.
    pub keep: usize,
    /// Times each of those is turned to suit its net and has a net chosen
    /// afresh.
    pub rounds: u32,
    /// Small turns tried in each of those rounds.
    pub steps: u32,
    /// Orders of the sides to make a net from, for each.
    pub candidates: u32,
}

impl Default for DymaxionOptions {
    fn default() -> Self {
        Self {
            seed: 0,
            trials: 1500,
            keep: 32,
            rounds: 2,
            steps: 300,
            candidates: 240,
        }
    }
}

/// What the search found.
#[derive(Clone, Debug, PartialEq)]
pub struct DymaxionSolution {
    pub orientation: Orientation,
    pub net: DymaxionNet,
    /// The share of the net's torn sides that is land.
    pub torn: f64,
    /// The share of its bounding box that the net fills.
    pub fill: f64,
    /// The width of the net over its height.
    pub aspect: f64,
}

/// The pairs of faces that share a side, and its two vertices, lowest first.
fn face_pairs() -> Vec<(usize, usize, [usize; 2])> {
    (0..20)
        // A face shares all three vertices with itself, and so no side.
        .flat_map(|a| (a..20).map(move |b| (a, b)))
        .filter_map(|(a, b)| {
            let mut ends = shared(a, b)?;
            ends.sort_unstable();
            Some((a, b, ends))
        })
        .collect()
}

/// The 30 sides, by their vertices.
fn edges() -> Vec<[usize; 2]> {
    let mut edges: Vec<_> = face_pairs().into_iter().map(|(.., ends)| ends).collect();
    edges.sort_unstable();
    edges
}

/// The share of the great-circle arc from `a` to `b` that is land, looked at in
/// `count` places evenly spread along the chord.
fn arc_land(mask: &LandMask, a: [f64; 3], b: [f64; 3], count: u32) -> f64 {
    let step = 1.0 / f64::from(count - 1);
    let land = (0..count)
        .filter(|&i| {
            let t = f64::from(i) * step;
            let v: [f64; 3] = std::array::from_fn(|k| a[k] * (1.0 - t) + b[k] * t);
            let (lon, lat) = lonlat_from_vector(v);
            mask.at(lon, lat)
        })
        .count();
    f64::from(u32::try_from(land).expect("few")) / f64::from(count)
}

fn turned_vertices(attitude: Orientation) -> [[f64; 3]; 12] {
    vertices().map(|v| attitude.rotate(v))
}

/// The mean share of land along the 30 sides of the icosahedron.
fn sides_land(mask: &LandMask, edges: &[[usize; 2]], attitude: Orientation) -> f64 {
    let v = turned_vertices(attitude);
    let sum: f64 = edges
        .iter()
        .map(|&[a, b]| arc_land(mask, v[a], v[b], EDGE_SAMPLES))
        .sum();
    sum / 30.0
}

/// The share of land along the side of each of [`face_pairs`].
fn pair_land(mask: &LandMask, attitude: Orientation) -> Vec<f64> {
    let v = turned_vertices(attitude);
    face_pairs()
        .into_iter()
        .map(|(.., [a, b])| arc_land(mask, v[a], v[b], PAIR_SAMPLES))
        .collect()
}

/// A tree over the faces that takes the face pairs in `order`, each unless its
/// two are joined already, as parents from face 0.
fn spanning_tree(order: &[(usize, usize)]) -> [Option<usize>; 20] {
    // Which part of the forest so far each face is in.
    let mut part: [usize; 20] = std::array::from_fn(|f| f);
    let mut joined: [Vec<usize>; 20] = std::array::from_fn(|_| Vec::new());
    for &(a, b) in order {
        let (from, to) = (part[a], part[b]);
        if from != to {
            part = part.map(|p| if p == from { to } else { p });
            joined[a].push(b);
            joined[b].push(a);
        }
    }
    let mut parents = [None; 20];
    let mut waiting = vec![0];
    while let Some(face) = waiting.pop() {
        for &next in &joined[face] {
            if Some(next) != parents[face] {
                parents[next] = Some(face);
                waiting.push(next);
            }
        }
    }
    parents
}

/// The width and height of the box round a layout.
fn size(layout: &Layout) -> (f64, f64) {
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for corner in layout.iter().flatten() {
        for i in 0..2 {
            low[i] = low[i].min(corner[i]);
            high[i] = high[i].max(corner[i]);
        }
    }
    (high[0] - low[0], high[1] - low[1])
}

/// The turn that gives a layout the smallest box, and lays that box on its
/// long side.
fn best_turn(layout: &Layout) -> f64 {
    let mut best = (f64::INFINITY, 0.0, false);
    for i in 0..TURNS {
        let angle = f64::from(i) * (PI / f64::from(TURNS));
        let (width, height) = size(&turned(layout, angle));
        if width * height * LEVEL < best.0 {
            best = (width * height, angle, height > width * LEVEL);
        }
    }
    let (_, angle, upright) = best;
    if upright { angle + PI / 2.0 } else { angle }
}

/// One net, and what is said for and against it.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    parents: [Option<usize>; 20],
    angle: f64,
    torn: f64,
    fill: f64,
    aspect: f64,
}

impl Candidate {
    /// Land torn counts for most, then room wasted, then a box longer than two
    /// to one, which is a poor page however full it is.
    fn score(&self) -> f64 {
        2.5 * self.torn + (1.0 - self.fill) + 0.6 * (self.aspect / 2.0 - 1.0).max(0.0)
    }

    /// The vertices at the ends of the sides the net tears.
    fn torn_sides(&self) -> Vec<[usize; 2]> {
        face_pairs()
            .into_iter()
            .filter(|&(a, b, _)| !joins(&self.parents, a, b))
            .map(|(.., ends)| ends)
            .collect()
    }
}

/// Whether a tree holds the side two faces share.
fn joins(parents: &[Option<usize>; 20], a: usize, b: usize) -> bool {
    parents[a] == Some(b) || parents[b] == Some(a)
}

/// The net of a tree. `land` is that along the side of each of `pairs`.
#[allow(
    clippy::large_types_passed_by_value,
    reason = "kept in what is returned"
)]
fn candidate(
    parents: [Option<usize>; 20],
    pairs: &[(usize, usize, [usize; 2])],
    land: &[f64],
) -> Candidate {
    let flat = unfold(&parents);
    let torn: f64 = pairs
        .iter()
        .zip(land)
        .filter(|((a, b, _), _)| !joins(&parents, *a, *b))
        .map(|(_, &land)| land)
        .sum();
    let angle = best_turn(&flat);
    let (width, height) = size(&turned(&flat, angle));
    let face = 3.0_f64.sqrt() / 4.0 * side() * side();
    Candidate {
        parents,
        angle,
        // 30 sides, of which the tree holds 19.
        torn: torn / 11.0,
        fill: f64::from(u8::try_from(FACES.len()).expect("20")) * face / (width * height),
        aspect: width / height,
    }
}

/// The standard deviation of the noise on the land for the `attempt`th order.
fn jitter(attempt: u32) -> f64 {
    0.03 + 0.30 * f64::from(attempt % 7) / 6.0
}

/// The pairs in the order of the `attempt`th candidate: most land first, the
/// land jittered by more or less for all but the first.
fn order(
    pairs: &[(usize, usize, [usize; 2])],
    land: &[f64],
    seed: u64,
    attempt: u32,
) -> Vec<(usize, usize)> {
    let mut weighted: Vec<(f64, usize, usize)> = pairs
        .iter()
        .zip(land)
        .map(|(&(a, b, _), &land)| (land, a, b))
        .collect();
    if attempt == 0 {
        // Equal land by the higher faces first, as the Python has it.
        weighted.sort_by(|x, y| y.0.total_cmp(&x.0).then((y.1, y.2).cmp(&(x.1, x.2))));
    } else {
        let sigma = jitter(attempt);
        let mut rng = Rng::stream(seed, Purpose::Net, attempt);
        for two in weighted.chunks_mut(2) {
            for (pair, noise) in two.iter_mut().zip(rng.normal_pair()) {
                pair.0 += sigma * noise;
            }
        }
        weighted.sort_by(|x, y| y.0.total_cmp(&x.0));
    }
    weighted.into_iter().map(|(_, a, b)| (a, b)).collect()
}

/// The best net of `candidates` for the land along the sides.
fn choose_net(land: &[f64], seed: u64, candidates: u32) -> Option<Candidate> {
    let pairs = face_pairs();
    let made = |attempt| {
        candidate(
            spanning_tree(&order(&pairs, land, seed, attempt)),
            &pairs,
            land,
        )
    };
    #[cfg(feature = "rayon")]
    let all: Vec<_> = (0..candidates).into_par_iter().map(made).collect();
    #[cfg(not(feature = "rayon"))]
    let all: Vec<_> = (0..candidates).map(made).collect();
    all.into_iter()
        .min_by(|a, b| a.score().total_cmp(&b.score()))
}

/// The attitude of trial `index`.
fn attitude(seed: u64, index: u32) -> Orientation {
    Rng::stream(seed, Purpose::Attitude, index).orientation()
}

/// The `keep` attitudes of `trials` with the least land along their sides,
/// least first and, among equals, earliest first.
fn shortlist(mask: &LandMask, options: &DymaxionOptions) -> Vec<Orientation> {
    let edges = edges();
    let land = |i| {
        let q = attitude(options.seed, i);
        (sides_land(mask, &edges, q), q)
    };
    #[cfg(feature = "rayon")]
    let mut all: Vec<_> = (0..options.trials).into_par_iter().map(land).collect();
    #[cfg(not(feature = "rayon"))]
    let mut all: Vec<_> = (0..options.trials).map(land).collect();
    // A stable sort.
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().take(options.keep).map(|(_, q)| q).collect()
}

/// The turn tried by step `i` of `steps`.
fn step(i: u32, steps: u32) -> f64 {
    FIRST_STEP * LAST_STEP.powf(f64::from(i) / f64::from(steps))
}

/// `from`, turned by small random steps, each kept if it lays less land along
/// `sides`.
fn refine(
    mask: &LandMask,
    sides: &[[usize; 2]],
    from: Orientation,
    rng: &mut Rng,
    steps: u32,
) -> Orientation {
    let torn = |q| {
        let v = turned_vertices(q);
        let each = sides
            .iter()
            .map(|&[a, b]| arc_land(mask, v[a], v[b], PAIR_SAMPLES));
        each.sum::<f64>()
    };
    let (mut best, mut least) = (from, torn(from));
    for i in 0..steps {
        let tried = rng.near(best, step(i, steps));
        let land = torn(tried);
        if land < least {
            (best, least) = (tried, land);
        }
    }
    best
}

/// The best net found for one shortlisted attitude, the `index`th, and the
/// attitude as it has been turned to suit it.
fn suited(
    mask: &LandMask,
    options: &DymaxionOptions,
    index: u32,
    attitude: Orientation,
) -> Option<(Orientation, Candidate)> {
    let choose = |q| choose_net(&pair_land(mask, q), options.seed, options.candidates);
    let mut best = (attitude, choose(attitude)?);
    let mut rng = Rng::stream(options.seed, Purpose::Chain, index);
    for _ in 0..options.rounds {
        let q = refine(mask, &best.1.torn_sides(), best.0, &mut rng, options.steps);
        let net = choose(q)?;
        // The one in hand stays unless the new one is better.
        best = [best, (q, net)]
            .into_iter()
            .min_by(|a, b| a.1.score().total_cmp(&b.1.score()))?;
    }
    Some(best)
}

/// The attitude and net that suit a world: see the module's own words.
///
/// With the `rayon` feature the work is shared over the current rayon thread
/// pool. The result is the same however many threads there are.
///
/// # Errors
///
/// [`SolveError`] for a world with hardly any land or hardly any sea, or for
/// options with nothing to do.
///
/// # Panics
///
/// Never: the net found is one, and the shortlist is counted in `u32`.
pub fn solve_dymaxion(
    mask: &LandMask,
    options: &DymaxionOptions,
) -> Result<DymaxionSolution, SolveError> {
    SolveError::check(mask)?;
    let kept = shortlist(mask, options);
    let one = |(i, &q): (usize, &Orientation)| {
        suited(mask, options, u32::try_from(i).expect("a shortlist"), q)
    };
    #[cfg(feature = "rayon")]
    let all: Vec<_> = kept.par_iter().enumerate().filter_map(one).collect();
    #[cfg(not(feature = "rayon"))]
    let all: Vec<_> = kept.iter().enumerate().filter_map(one).collect();
    // The first of those that score best.
    let (orientation, found) = all
        .into_iter()
        .min_by(|a, b| a.1.score().total_cmp(&b.1.score()))
        .ok_or(SolveError::Options)?;
    let tree = found
        .parents
        .map(|p| p.map_or(-1, |p| i64::try_from(p).expect("a face")));
    Ok(DymaxionSolution {
        orientation,
        net: DymaxionNet::new(&tree, found.angle).expect("a net already unfolded"),
        torn: found.torn,
        fill: found.fill,
        aspect: found.aspect,
    })
}

#[cfg(test)]
mod tests;
