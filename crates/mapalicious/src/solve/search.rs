//! The search: random orientations, the best of them refined by steps that
//! shrink, and the choice among what comes out. It does no scoring itself. It
//! hands out batches of orientations and is given their scores, so that a
//! scorer may take its time, as a graphics card's does.

use std::ops::Range;

use super::random::{Purpose, Rng};
use super::{Score, SolveError, Solver};
use crate::{Frame, Orientation};

/// The most of the cut's length that may cross land before the search has to
/// make do.
const CUT_MAX: f64 = 0.11;
/// The most that may be missized before it has to, as a share of all the
/// land and of the worst area: the defaults of
/// [`SearchOptions::max_missized`]. Of the test worlds only Vesper has had
/// nothing within the cut's limit and the corner's.
const MOST_GLOBAL: f64 = 0.03;
const MOST_LOCAL: f64 = 0.09;

/// How far within the missized limit the search aims. It ends where its few
/// samples flatter it most, and what is over the limit on finer ones is thrown
/// out. On the test worlds the two differ by about 0.1 of a percent in the
/// middle of ten seeds. Aiming at the limit itself gained up to 1.2% of shape
/// and lost up to a point of cut. The cut's limit needs no margin. This is for
/// a limit of [`MOST_GLOBAL`], and another has its margin in proportion.
const MARGIN: f64 = 0.005;

/// What the share of the cut on land counts for beside the shape, within the
/// limits as well as beyond them: a person sees a continent torn in two long
/// before shapes a little worse. A point of the border taken off land is worth
/// 0.001 of shape, some 0.4% of it. On the test worlds, over ten seeds, this
/// takes the cut from 10% of the border to none on synth-labelled and under 1%
/// on Earth, and from 11% to 7% on synth-political, for at most 2.6% of shape.
/// At 0.07 synth-labelled keeps 8%; at 0.15 synth-parchment pays 2% more.
const CUT_WEIGHT: f64 = 0.1;

/// The same for [`Priority::Cuts`]: a point of the border is worth 0.05 of
/// shape, so shape decides only between cuts about equal. It is the weight that
/// came to (nearly) the least cut found within the limits on the test worlds.
/// Less keeps some of Earth's cut for the sake of shape. More finds little less
/// cut, and the search, led almost by the cut alone, ends with worse shapes.
const CUTS_FIRST: f64 = 5.0;

/// What each share of missized land over the limit costs refinement, for
/// either priority. With the cut weighed fifty times heavier it has to be
/// steeper too: at 6, a search for fewest cuts goes over the limit to save cut,
/// and may then find nothing within it, as on synth-height held to 1%. Much
/// steeper, and it cannot pass through forbidden ground.
const OVER_GLOBAL: f64 = 6.0;
const OVER_GLOBAL_CUTS_FIRST: f64 = 60.0;
/// The same for a limit on the worst area. The same land over the limit is a
/// larger share of a zone than of all the land, so these are less steep.
const OVER_LOCAL: f64 = 2.8;
const OVER_LOCAL_CUTS_FIRST: f64 = 28.0;

/// How far the choice had to go from the usual limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// Within the usual limits.
    Usual,
    /// Nothing was within those, so they were widened.
    Wider,
    /// Nothing was within those either: the best whatever the limits.
    Any,
}

impl Tier {
    /// The tiers, the strictest first.
    pub const ALL: [Self; 3] = [Self::Usual, Self::Wider, Self::Any];

    /// The most `cut` and `missized` this tier allows of a search for at
    /// most `max_missized`: see [`SearchOptions::max_missized`].
    #[must_use]
    pub fn limits(self, max_missized: f64) -> (f64, f64) {
        match self {
            Self::Usual => (CUT_MAX, max_missized),
            Self::Wider => (CUT_MAX * 1.3, max_missized * 2.0),
            Self::Any => (1.0, 1.0),
        }
    }

    fn holds(self, score: Score, max_missized: f64, of: MissizedScope) -> bool {
        let (cut, missized) = self.limits(max_missized);
        score.cut <= cut && score.missized_in(of) <= missized
    }
}

/// What the cut adds to the shape: see [`CUT_WEIGHT`] and [`CUTS_FIRST`].
fn torn(score: Score, priority: Priority) -> f64 {
    let weight = match priority {
        Priority::Shapes => CUT_WEIGHT,
        Priority::Cuts => CUTS_FIRST,
    };
    weight * score.cut
}

/// What refinement descends: the shape and the cut, weighed by `priority`, and
/// dearly for going over a limit. An orientation usually has to pass through
/// forbidden ground to reach the good. A score of the cut alone, the rest zero,
/// costs no more than the whole score, which lets a scorer stop early.
pub(super) fn cost(score: Score, max_missized: f64, of: MissizedScope, priority: Priority) -> f64 {
    // In this order 3% aims at MOST_GLOBAL - MARGIN to the last bit.
    let margin = MARGIN * (max_missized / MOST_GLOBAL);
    let steep = match (of, priority) {
        (MissizedScope::Global, Priority::Shapes) => OVER_GLOBAL,
        (MissizedScope::Global, Priority::Cuts) => OVER_GLOBAL_CUTS_FIRST,
        (MissizedScope::Local, Priority::Shapes) => OVER_LOCAL,
        (MissizedScope::Local, Priority::Cuts) => OVER_LOCAL_CUTS_FIRST,
    };
    torn(score, priority) + penalised(score, max_missized - margin, of, steep)
}

/// The shape, and dearly for more cut than allowed or a share of missized
/// land, `of` which it is, over `most_missized`, `steep` for each share of it.
fn penalised(score: Score, most_missized: f64, of: MissizedScope, steep: f64) -> f64 {
    score.shape_excess
        + 20.0 * (score.cut - CUT_MAX).max(0.0)
        + steep * (score.missized_in(of) - most_missized).max(0.0)
}

/// The least of shape and cut together, weighed by `priority`, among those
/// within the strictest limits that any are, the first of equals. Returns its
/// place in `scores`, which must not be empty.
fn choose(
    scores: &[Score],
    max_missized: f64,
    of: MissizedScope,
    priority: Priority,
) -> (usize, Tier) {
    for tier in Tier::ALL {
        let within = (scores.iter().enumerate()).filter(|(_, s)| tier.holds(**s, max_missized, of));
        let merit = |s: &Score| s.shape_excess + torn(*s, priority);
        let best = within.min_by(|a, b| merit(a.1).total_cmp(&merit(b.1)));
        if let Some((at, _)) = best {
            return (at, tier);
        }
    }
    // Unreachable for true scores, which are all within the last tier.
    (0, Tier::Any)
}

/// Which [`Frame`]s to search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameChoice {
    /// Both, and the better of the two answers: the same as solving for each
    /// alone, but for scoring the random orientations once.
    #[default]
    Auto,
    Classic,
    /// The wide frame, at whatever slide suits.
    Wide,
}

impl FrameChoice {
    /// Whether the classic and the wide frame are among these.
    pub(super) fn holds(self) -> [bool; 2] {
        [self != Self::Wide, self != Self::Classic]
    }
}

/// What [`SearchOptions::max_missized`] is a share of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MissizedScope {
    /// All the land: see [`Score::misscaled`].
    Global,
    /// The zone of the worst area of the tetrahedron, where sizes are
    /// grossly wrong: see
    /// [`Score::misscaled_local`].
    #[default]
    Local,
}

impl MissizedScope {
    /// Both, the default first.
    pub const ALL: [Self; 2] = [Self::Local, Self::Global];

    /// What the command line and an orientation file call it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Local => "local",
        }
    }

    /// The limit on missized land that goes with it where none is chosen:
    /// see [`SearchOptions::max_missized`].
    #[must_use]
    pub fn default_limit(self) -> f64 {
        match self {
            Self::Global => MOST_GLOBAL,
            Self::Local => MOST_LOCAL,
        }
    }
}

/// What leads among answers within the same limits: step 3 of the order set
/// out in [`SearchOptions`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    /// True shapes: shape and a tenth of the cut together.
    #[default]
    Shapes,
    /// The fewest cuts across land, shape deciding only between answers about
    /// equal in that.
    Cuts,
}

impl Priority {
    /// Both, the default first.
    pub const ALL: [Self; 2] = [Self::Shapes, Self::Cuts];

    /// What the command line and an orientation file call it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Shapes => "shapes",
            Self::Cuts => "cuts",
        }
    }
}

/// How hard to search, and for what.
///
/// For what, in this order, each only deciding between answers that are equal
/// in those before it:
///
/// 1. What was chosen: the [`frame`](Self::frame), the limit on missized land
///    ([`max_missized`](Self::max_missized)) and what that is a share of
///    ([`missized_scope`](Self::missized_scope)). No other frame is looked at, and
///    the limit is the one of the next step.
/// 2. The limits: that one, and at most 11% of the border on land. If no answer
///    found is within both, both are loosened together, the missized one to
///    twice and the cut's to 1.3 times, and if none is within those either,
///    they are dropped. [`Solution::tier`] says which, and the verdict says it
///    in words.
/// 3. Among the answers within the limits, the best by
///    [`priority`](Self::priority).
/// 4. In the wide frame, where it is slid to: of the slides with at most half
///    a percent more of the border on land than the least has, and no more
///    than the limit allows, the one with the least land near the two ends.
///    Nothing but the cut differs between slides.
/// 5. Of that answer and the same upside down, which score alike, the one with
///    north more nearly up over the land, or the one found if they are alike.
///
/// The search is led the same way: going over a limit costs it dearly, and the
/// priority sets what else it descends.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchOptions {
    pub frame: FrameChoice,
    /// Which random numbers: the same seed gives the same answer.
    pub seed: u64,
    /// The most that may be grossly the wrong size, by area of the globe,
    /// before the search has to make do: a share of what
    /// [`missized_scope`](Self::missized_scope) says, more than 0 and at most 1.
    /// Less of it is bought with more cuts or worse shapes. The default goes
    /// with `missized_scope`: see [`MissizedScope::default_limit`].
    pub max_missized: f64,
    pub missized_scope: MissizedScope,
    pub priority: Priority,
    /// Random orientations to start from.
    pub trials: u32,
    /// How many of the best of them to refine.
    pub keep: usize,
    /// A round of refinement for each, giving the step of that round: the
    /// standard deviation added to each part of a quaternion. Each round is a
    /// wait for a scorer that answers in its own time, so they are few and
    /// wide.
    pub steps: Vec<f64>,
    /// Steps tried from each orientation in a round, the best being taken if it
    /// is an improvement.
    pub tries: u32,
    /// The most orientations to ask to have scored at once. The answer does not
    /// depend on it.
    pub batch: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            frame: FrameChoice::Auto,
            seed: 0,
            max_missized: MissizedScope::default().default_limit(),
            missized_scope: MissizedScope::default(),
            priority: Priority::Shapes,
            trials: 40_000,
            keep: 32,
            steps: [0.06, 0.03, 0.015, 0.007, 0.003]
                .into_iter()
                .flat_map(|step| [step; 2])
                .collect(),
            tries: 128,
            batch: 4096,
        }
    }
}

/// What the search found.
#[derive(Clone, Debug, PartialEq)]
pub struct Solution {
    pub orientation: Orientation,
    /// The frame it is for, with its slide.
    pub frame: Frame,
    /// Scored exactly.
    pub score: Score,
    pub tier: Tier,
    /// The limit that was asked for: see [`SearchOptions::max_missized`].
    pub max_missized: f64,
    pub missized_scope: MissizedScope,
    pub priority: Priority,
}

#[derive(Clone, Debug)]
struct Chain {
    /// Whether it is refined for the wide frame.
    wide: bool,
    best: Orientation,
    cost: f64,
    rng: Rng,
}

#[derive(Clone, Debug)]
enum Stage {
    /// Scoring the random orientations: those of `asked` are out.
    Trials {
        asked: Range<u32>,
        /// The best so far for the classic frame and for the wide one, as
        /// `(cost, trial)`, best first.
        best: [Vec<(f64, u32)>; 2],
    },
    /// Round `round` of refinement. The batch holds `tries` for each chain, of
    /// which `costs` has those scored.
    Refine {
        chains: Vec<Chain>,
        round: usize,
        proposals: Vec<Orientation>,
        costs: Vec<f64>,
    },
    Done(Vec<Chain>),
}

/// A search under way. Ask for [`next_batch`](Self::next_batch), score it for
/// the frames [`wants`](Self::wants) says, [`supply`](Self::supply) the scores,
/// or [`supply_both`](Self::supply_both), until there is no batch left, and
/// then [`finish`](Self::finish). Dropping it cancels it.
#[derive(Clone, Debug)]
pub struct Search {
    options: SearchOptions,
    stage: Stage,
    /// The batch that is out, empty when none is.
    batch: Vec<Orientation>,
    /// For each of the batch, the cost it has to beat.
    ceilings: Vec<f64>,
    scored: u64,
}

impl Search {
    /// # Errors
    ///
    /// [`SolveError::Options`] if `trials`, `keep`, `tries` or `batch` is zero,
    /// a step is not a positive number, or `max_missized` is not more than 0
    /// and at most 1.
    pub fn new(options: SearchOptions) -> Result<Self, SolveError> {
        if options.trials == 0 || options.keep == 0 || options.tries == 0 || options.batch == 0 {
            return Err(SolveError::Options);
        }
        let limit = options.max_missized > 0.0 && options.max_missized <= 1.0;
        if !limit || !options.steps.iter().all(|&s| s > 0.0 && s.is_finite()) {
            return Err(SolveError::Options);
        }
        Ok(Self {
            options,
            stage: Stage::Trials {
                asked: 0..0,
                best: [Vec::new(), Vec::new()],
            },
            batch: Vec::new(),
            ceilings: Vec::new(),
            scored: 0,
        })
    }

    fn trial(&self, index: u32) -> Orientation {
        Rng::stream(self.options.seed, Purpose::Trial, index).orientation()
    }

    /// The orientations to score next, or `None` when the search is over. Until
    /// the scores are supplied this gives the same batch again.
    pub fn next_batch(&mut self) -> Option<&[Orientation]> {
        if self.batch.is_empty() {
            let size = self.options.batch;
            match &self.stage {
                Stage::Trials { asked, best } => {
                    // What it takes to get into either list.
                    let ceiling = (self.options.frame.holds().into_iter().zip(best))
                        .filter(|&(held, _)| held)
                        .map(|(_, best)| {
                            let worst = best.get(self.options.keep - 1);
                            worst.map_or(f64::INFINITY, |&(cost, _)| cost)
                        })
                        .fold(0.0, f64::max);
                    let from = asked.end;
                    let left = self.options.trials - from;
                    let take = u32::try_from(size).map_or(left, |size| size.min(left));
                    let range = from..from + take;
                    self.batch = range.clone().map(|i| self.trial(i)).collect();
                    self.ceilings = vec![ceiling; self.batch.len()];
                    let Stage::Trials { asked, .. } = &mut self.stage else {
                        unreachable!("just matched");
                    };
                    *asked = range;
                }
                Stage::Refine {
                    chains,
                    proposals,
                    costs,
                    ..
                } => {
                    let tries = self.options.tries as usize;
                    // A batch keeps to one frame.
                    let classic = chains.iter().filter(|c| !c.wide).count() * tries;
                    let end = if costs.len() < classic {
                        classic
                    } else {
                        proposals.len()
                    };
                    let rest = &proposals[costs.len()..end];
                    self.batch = rest[..rest.len().min(size)].to_vec();
                    self.ceilings = (costs.len()..)
                        .take(self.batch.len())
                        .map(|at| chains[at / tries].cost)
                        .collect();
                }
                Stage::Done(_) => return None,
            }
        }
        Some(&self.batch)
    }

    /// Whether the batch out is of a search for both frames that is still
    /// scoring random orientations.
    fn wants_both(&self) -> bool {
        matches!(self.stage, Stage::Trials { .. }) && self.options.frame == FrameChoice::Auto
    }

    /// The frames that the batch out is to be scored for. `Auto`, both, is
    /// asked only of a search for both, while it scores random orientations.
    #[must_use]
    pub fn wants(&self) -> FrameChoice {
        match &self.stage {
            Stage::Refine {
                chains,
                proposals,
                costs,
                ..
            } => {
                let tries = self.options.tries as usize;
                let next = (costs.len()).min(proposals.len().saturating_sub(1));
                if chains[next / tries].wide {
                    FrameChoice::Wide
                } else {
                    FrameChoice::Classic
                }
            }
            _ => self.options.frame,
        }
    }

    /// For each orientation of the batch that is out, the cost it has to beat
    /// to matter. A scorer may give up on one as soon as its cut alone puts it
    /// over, and report only the cut, the rest as zero: see
    /// [`Solver::score_batch`]. A scorer may as well score it all.
    #[must_use]
    pub fn ceilings(&self) -> &[f64] {
        &self.ceilings[..self.batch.len()]
    }

    /// Takes the scores of the batch that is out, in its order, when it
    /// [`wants`](Self::wants) one frame. The cut is that frame's: for the wide
    /// frame, at the slide where it is least.
    ///
    /// # Panics
    ///
    /// If there is not a score for each orientation of the batch, or no batch
    /// is out, or it wants both frames.
    pub fn supply(&mut self, scores: &[Score]) {
        assert!(
            !self.wants_both(),
            "this batch wants the scores of both frames"
        );
        self.take(scores, None);
    }

    /// As [`supply`](Self::supply), when the batch wants both frames: `scores`
    /// with the classic frame's cut, and `wide` the wide frame's cut of each,
    /// at the slide where it is least. Shape and size are the same in both.
    ///
    /// # Panics
    ///
    /// As [`supply`](Self::supply), or if it wants one frame only.
    pub fn supply_both(&mut self, scores: &[Score], wide: &[f64]) {
        assert!(
            self.wants_both() && wide.len() == scores.len(),
            "this batch wants a cut of each frame for each orientation"
        );
        self.take(scores, Some(wide));
    }

    fn take(&mut self, scores: &[Score], wide: Option<&[f64]>) {
        assert!(
            !self.batch.is_empty() && scores.len() == self.batch.len(),
            "a score is wanted for each orientation of the batch"
        );
        self.batch.clear();
        self.scored += scores.len() as u64;
        match &mut self.stage {
            Stage::Trials { asked, best } => {
                let keep = self.options.keep;
                let held = self.options.frame.holds();
                for (at, (trial, &score)) in asked.clone().zip(scores).enumerate() {
                    for (frame, best) in best.iter_mut().enumerate() {
                        if !held[frame] {
                            continue;
                        }
                        let cut = match wide {
                            Some(wide) if frame == 1 => wide[at],
                            _ => score.cut,
                        };
                        let score = Score { cut, ..score };
                        let o = &self.options;
                        let cost = cost(score, o.max_missized, o.missized_scope, o.priority);
                        // After any that cost the same: the earlier trial wins.
                        let place = best.partition_point(|&(c, _)| c <= cost);
                        if place < keep {
                            best.truncate(keep - 1);
                            best.insert(place, (cost, trial));
                        }
                    }
                }
                if asked.end == self.options.trials {
                    // Each frame's chains draw the numbers they would draw if
                    // it were searched alone.
                    let mut chains = Vec::new();
                    for (frame, kept) in std::mem::take(best).iter().enumerate() {
                        for (chain, &(cost, trial)) in (0u32..).zip(kept) {
                            chains.push(Chain {
                                wide: frame == 1,
                                best: self.trial(trial),
                                cost,
                                rng: Rng::stream(self.options.seed, Purpose::Chain, chain),
                            });
                        }
                    }
                    self.round(chains, 0);
                }
            }
            Stage::Refine {
                chains,
                round,
                proposals,
                costs,
            } => {
                let (limit, of) = (self.options.max_missized, self.options.missized_scope);
                let priority = self.options.priority;
                costs.extend(scores.iter().map(|&s| cost(s, limit, of, priority)));
                if costs.len() == proposals.len() {
                    let tries = self.options.tries as usize;
                    let each = proposals.chunks(tries).zip(costs.chunks(tries));
                    for (chain, (proposals, costs)) in chains.iter_mut().zip(each) {
                        for (&q, &cost) in proposals.iter().zip(costs) {
                            if cost < chain.cost {
                                (chain.best, chain.cost) = (q, cost);
                            }
                        }
                    }
                    let (chains, next) = (std::mem::take(chains), *round + 1);
                    self.round(chains, next);
                }
            }
            Stage::Done(_) => unreachable!("no batch is out when done"),
        }
    }

    /// Sets out round `round`, or ends the search if there is none.
    fn round(&mut self, mut chains: Vec<Chain>, round: usize) {
        let Some(&step) = self.options.steps.get(round) else {
            self.stage = Stage::Done(chains);
            return;
        };
        let mut proposals = Vec::new();
        for chain in &mut chains {
            let from = chain.best;
            proposals.extend((0..self.options.tries).map(|_| chain.rng.near(from, step)));
        }
        self.stage = Stage::Refine {
            chains,
            round,
            proposals,
            costs: Vec::new(),
        };
    }

    /// The share of the scoring done, from 0 to 1.
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "a share, roughly")]
    pub fn progress(&self) -> f64 {
        let o = &self.options;
        let frames = if o.frame == FrameChoice::Auto { 2 } else { 1 };
        let chains = (o.keep.min(o.trials as usize) * frames) as u64;
        let all = u64::from(o.trials) + chains * u64::from(o.tries) * o.steps.len() as u64;
        self.scored as f64 / all as f64
    }

    /// Scores what the refinement arrived at exactly, and chooses, among both
    /// frames if both were searched. `judge` should be a solver of the same
    /// mask on [`Samples::dense`]: the choice, the slide, the tier and the
    /// score given are its own. A wide answer is then slid to keep land from
    /// its ends, which changes its slide and, a little, its cut. Last it is
    /// turned upside down, which changes none of those, if that puts north more
    /// nearly up over the land.
    /// `None` if the search is not over, or if it was
    /// for the wide frame and `judge` has no samples of it.
    ///
    /// [`Samples::dense`]: super::Samples::dense
    #[must_use]
    pub fn finish(self, judge: &Solver) -> Option<Solution> {
        let Stage::Done(chains) = self.stage else {
            return None;
        };
        let each: Vec<(bool, Orientation)> = chains.iter().map(|c| (c.wide, c.best)).collect();
        let found = judge.score_each(&each)?;
        let scores: Vec<Score> = found.iter().map(|&(score, _)| score).collect();
        let (max_missized, missized_scope) =
            (self.options.max_missized, self.options.missized_scope);
        let priority = self.options.priority;
        let (at, tier) = choose(&scores, max_missized, missized_scope, priority);
        let (q, mut frame, mut score) = (each[at].1, found[at].1, scores[at]);
        if let Frame::Wide(_) = frame {
            let most = tier.limits(max_missized).0;
            if let Some((cut, slide)) = judge.clear_slide(q, most) {
                (frame, score.cut) = (Frame::Wide(slide), cut);
            }
        }
        let (orientation, frame) = judge.right_way_up(q, frame);
        Some(Solution {
            orientation,
            frame,
            score,
            tier,
            max_missized,
            missized_scope,
            priority,
        })
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "these results are exact")]
mod tests {
    use proptest::{prop_assert, proptest};

    use super::MissizedScope::{Global, Local};
    use super::Priority::{Cuts, Shapes};
    use super::*;
    use crate::LandMask;
    use crate::solve::Samples;
    use crate::tetra::mesh_support::{read_f64, repo_root};

    fn score(cut: f64, shape_excess: f64, misscaled: f64) -> Score {
        Score {
            cut,
            shape_excess,
            misscaled,
            misscaled_local: 0.0,
        }
    }

    /// The Python's metrics, three to a row.
    fn metrics(name: &str) -> Vec<Score> {
        let a = read_f64(name);
        a.data.chunks(3).map(|m| score(m[0], m[1], m[2])).collect()
    }

    #[test]
    fn the_cost_is_the_pythons() {
        let scores = metrics("solver/synthetic/tetra_initial_metrics.npy");
        let want = read_f64("solver/synthetic/tetra_initial_penalised.npy");
        assert_eq!(scores.len(), 32);
        for (&s, &want) in scores.iter().zip(&want.data) {
            assert!(
                (penalised(s, 0.03, Global, 6.0) - want).abs() < 1e-14,
                "{s:?}"
            );
        }
    }

    #[test]
    fn the_cut_always_costs_and_going_over_a_limit_costs_more() {
        assert_eq!(cost(score(0.0, 0.25, 0.0), 0.03, Global, Shapes), 0.25);
        // A tenth of the cut, within the limit.
        assert!((cost(score(0.05, 0.25, 0.0), 0.03, Global, Shapes) - 0.255).abs() < 1e-14);
        assert!((cost(score(0.11, 0.25, 0.0), 0.03, Global, Shapes) - 0.261).abs() < 1e-14);
        // And 20 for each of what is over it.
        assert!((cost(score(0.21, 0.25, 0.0), 0.03, Global, Shapes) - 2.271).abs() < 1e-14);
        // The missized start to cost half a percent short of their limit.
        assert!((cost(score(0.0, 0.25, 0.025), 0.03, Global, Shapes) - 0.25).abs() < 1e-14);
        assert!((cost(score(0.0, 0.25, 0.125), 0.03, Global, Shapes) - 0.85).abs() < 1e-14);
    }

    proptest! {
        /// What a scorer may stop at, the cost of the cut alone, is never more
        /// than the cost of the whole score.
        #[test]
        fn the_cut_alone_never_costs_more_than_the_whole(
            cut in 0.0..=1.0_f64,
            shape in 0.0..10.0_f64,
            missized in 0.0..=1.0_f64,
        ) {
            prop_assert!(cost(score(cut, 0.0, 0.0), 0.03, Global, Shapes) <= cost(score(cut, shape, missized), 0.03, Global, Shapes));
        }
    }

    /// The margin is a sixth of the limit, as half a percent is of 3%.
    #[test]
    fn another_limit_has_its_margin_and_wider_tier_in_proportion() {
        let at = |missized, limit| cost(score(0.0, 0.25, missized), limit, Global, Shapes);
        assert_eq!(at(0.0083, 0.01), 0.25);
        assert!((at(0.0183, 0.01) - (0.25 + 6.0 * (0.0183 - 0.01 * 5.0 / 6.0))).abs() < 1e-14);
        assert_eq!(at(0.049, 0.06), 0.25);
        assert!((at(0.051, 0.06) - 0.256).abs() < 1e-14);
        // The default's own, to the last bit.
        let want: f64 = 0.25 + 6.0 * (0.9 - (0.03 - 0.005));
        assert_eq!(at(0.9, 0.03).to_bits(), want.to_bits());
        assert_eq!(Tier::Usual.limits(0.01), (0.11, 0.01));
        assert_eq!(Tier::Wider.limits(0.01).1, 0.02);
        assert_eq!(Tier::Any.limits(0.01), (1.0, 1.0));
        // Each tier holds by the limit asked for.
        let all = [
            score(0.0, 0.1, 0.025),
            score(0.0, 0.2, 0.015),
            score(0.0, 0.3, 0.009),
        ];
        assert_eq!(choose(&all, 0.03, Global, Shapes), (0, Tier::Usual));
        assert_eq!(choose(&all, 0.01, Global, Shapes), (2, Tier::Usual));
        assert_eq!(choose(&all[..2], 0.01, Global, Shapes), (1, Tier::Wider));
        assert_eq!(choose(&all[..1], 0.01, Global, Shapes), (0, Tier::Any));
    }

    /// Where being near the target costs missized land, a search held to less
    /// of it stops further off, and every chain within its limit.
    #[test]
    fn a_tighter_limit_is_searched_for() {
        let near = |q: Orientation| {
            let off = towards(q).shape_excess;
            score(0.0, off, (0.05 - off).max(0.0))
        };
        for (limit, within) in [(0.03, 0.025), (0.01, 0.01 * 5.0 / 6.0)] {
            let options = SearchOptions {
                max_missized: limit,
                trials: 2000,
                steps: vec![0.1, 0.1, 0.03, 0.03, 0.01, 0.003, 0.001, 0.001],
                ..small()
            };
            let (search, _) = run(options, near);
            let best = chains(&search)
                .into_iter()
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let got = near(best.unwrap().0).misscaled;
            assert!((got - within).abs() < 0.002, "{limit}: {got}");
        }
    }

    /// The judge's choice is by the limit that was searched for. The north is
    /// land, so as they are the first two samples are on it, and turned over
    /// the last two: with 2% and 1% missized.
    #[test]
    fn the_judge_chooses_by_the_limit_asked_for() {
        let (north, south, side) = ([0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]);
        let samples = Samples::from_parts(
            vec![side],
            vec![north, north, south, south],
            vec![98.0, 2.0, 99.0, 1.0],
            vec![0.1, 0.1, 0.3, 0.3],
            vec![false, true, false, true],
        )
        .unwrap();
        // Global north of 45, so that the border, on the equator, is at sea.
        let land: Vec<bool> = (0..16).map(|i| i < 4).collect();
        let mask = LandMask::from_bools(4, 4, &land).unwrap();
        let judge = Solver::new(&mask, &samples).unwrap();
        let over = Orientation::new(0.0, 1.0, 0.0, 0.0).unwrap();
        for (max_missized, want) in [(0.03, Orientation::IDENTITY), (0.015, over)] {
            let options = SearchOptions {
                max_missized,
                ..small()
            };
            let mut search = Search::new(options).unwrap();
            let chains = [Orientation::IDENTITY, over].map(|best| Chain {
                wide: false,
                best,
                cost: 0.0,
                rng: Rng::stream(0, Purpose::Chain, 0),
            });
            search.stage = Stage::Done(chains.to_vec());
            let found = search.finish(&judge).unwrap();
            assert_eq!((found.orientation, found.tier), (want, Tier::Usual));
            assert_eq!(found.max_missized.to_bits(), max_missized.to_bits());
        }
    }

    /// A limit on the worst area is a limit on it alone, with the margin and
    /// wider tier that the same number of all the land has, and a slope of its
    /// own past it.
    #[test]
    fn a_local_limit_is_on_the_worst_area_alone() {
        let with = |missized, misscaled_local| Score {
            misscaled_local,
            ..score(0.0, 0.25, missized)
        };
        assert_eq!(with(0.1, 0.2).missized_in(Global), 0.1);
        assert_eq!(with(0.1, 0.2).missized_in(Local), 0.2);
        assert_eq!(cost(with(0.9, 0.025), 0.03, Local, Shapes), 0.25);
        assert!((cost(with(0.0, 0.125), 0.03, Local, Shapes) - 0.53).abs() < 1e-14);
        assert!((cost(with(0.0, 0.125), 0.03, Local, Cuts) - 3.05).abs() < 1e-14);
        assert_eq!(cost(with(0.025, 0.9), 0.03, Global, Shapes), 0.25);
        assert_eq!(cost(with(0.0, 0.0083), 0.01, Local, Shapes), 0.25);
        assert!((cost(with(0.0, 0.051), 0.06, Local, Shapes) - 0.2528).abs() < 1e-14);
        // Over at the corners and not on the land, and the other way about.
        let all = [
            with(0.01, 0.09),
            Score {
                shape_excess: 0.3,
                ..with(0.035, 0.03)
            },
        ];
        assert_eq!(choose(&all, 0.03, Global, Shapes), (0, Tier::Usual));
        assert_eq!(choose(&all, 0.03, Local, Shapes), (1, Tier::Usual));
        assert_eq!(choose(&all, 0.02, Local, Shapes), (1, Tier::Wider));
        assert_eq!(choose(&all, 0.01, Local, Shapes), (0, Tier::Any));
    }

    /// With the same places, the judge gives the answer within the limit of the
    /// kind asked for. Identity has 3 of 100 of the land missized, which is
    /// 0.6 of the only zone on land, and turned over 2 of 100, 0.4 of it.
    #[test]
    fn the_judge_chooses_by_the_share_asked_for() {
        // Two places by one corner, one either side of the equator, and two
        // where sizes are true. Half a turn about x swaps north and south.
        let samples = Samples::from_parts(
            vec![[1.0, 0.0, 0.0]],
            vec![
                [0.1, 1.0, 0.1],
                [0.9, 0.1, 1.0],
                [0.1, -1.0, -0.1],
                [0.9, -0.1, 1.0],
            ],
            vec![97.0, 3.0, 98.0, 2.0],
            vec![0.1, 0.1, 0.3, 0.3],
            vec![false, true, false, true],
        )
        .unwrap();
        let land: Vec<bool> = (0..16).map(|i| i < 8).collect();
        let mask = LandMask::from_bools(4, 4, &land).unwrap();
        let judge = Solver::new(&mask, &samples).unwrap();
        let over = Orientation::new(0.0, 1.0, 0.0, 0.0).unwrap();
        for (max_missized, missized_scope, want) in [
            (0.035, Global, Orientation::IDENTITY),
            (0.7, Local, Orientation::IDENTITY),
            (0.5, Local, over),
        ] {
            let options = SearchOptions {
                max_missized,
                missized_scope,
                ..small()
            };
            let mut search = Search::new(options).unwrap();
            let chains = [Orientation::IDENTITY, over].map(|best| Chain {
                wide: false,
                best,
                cost: 0.0,
                rng: Rng::stream(0, Purpose::Chain, 0),
            });
            search.stage = Stage::Done(chains.to_vec());
            let found = search.finish(&judge).unwrap();
            assert_eq!((found.orientation, found.tier), (want, Tier::Usual));
            assert_eq!(found.missized_scope, missized_scope);
        }
    }

    /// The trials and the chains are ranked by the share asked for, too.
    #[test]
    fn a_local_limit_is_searched_for() {
        let near = |q: Orientation| {
            let off = towards(q).shape_excess;
            Score {
                misscaled_local: (0.05 - off).max(0.0),
                ..score(0.0, off, 0.0)
            }
        };
        let options = SearchOptions {
            missized_scope: Local,
            trials: 2000,
            steps: vec![0.1, 0.1, 0.03, 0.03, 0.01, 0.003, 0.001, 0.001],
            ..small()
        };
        let (search, _) = run(options, near);
        let chains = chains(&search);
        let best = chains.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let got = near(best.0).misscaled_local;
        assert!((got - 0.025).abs() < 0.002, "{got}");
    }

    #[test]
    fn a_little_shape_is_given_for_fewer_cuts() {
        let chosen = |shape| {
            choose(
                &[score(0.10, 0.300, 0.0), score(0.05, shape, 0.0)],
                0.03,
                Global,
                Shapes,
            )
            .0
        };
        // Half the cut less is worth up to 0.005 of shape.
        assert_eq!(chosen(0.3049), 1);
        assert_eq!(chosen(0.3051), 0);
        // The limits still come first.
        let all = [score(0.12, 0.2, 0.0), score(0.11, 0.3, 0.0)];
        assert_eq!(choose(&all, 0.03, Global, Shapes), (1, Tier::Usual));
    }

    /// A point of the border is 0.05 of shape to fewest cuts, and 0.001 to
    /// true shapes.
    #[test]
    fn the_priority_says_how_much_shape_a_cut_is_worth() {
        let chosen = |shape, priority| {
            choose(
                &[score(0.10, 0.300, 0.0), score(0.09, shape, 0.0)],
                0.03,
                Global,
                priority,
            )
            .0
        };
        assert_eq!(chosen(0.3009, Shapes), 1);
        assert_eq!(chosen(0.3011, Shapes), 0);
        assert_eq!(chosen(0.3499, Cuts), 1);
        assert_eq!(chosen(0.3501, Cuts), 0);
        // And so does the cost, over the limit on the cut too.
        let at = |cut| cost(score(cut, 0.25, 0.0), 0.03, Global, Cuts);
        assert!((at(0.05) - 0.5).abs() < 1e-14);
        assert!((at(0.21) - (0.25 + 1.05 + 2.0)).abs() < 1e-14);
        // Missized land over its limit costs ten times what it does to true
        // shapes, so that saving 4.7% of the border is not worth going 0.9% of
        // the land over.
        let over = |cut, missized, limit| cost(score(cut, 0.25, missized), limit, Global, Cuts);
        assert!((over(0.0, 0.125, 0.03) - (0.25 + 60.0 * 0.1)).abs() < 1e-13);
        assert!(over(0.047, 0.01 * 5.0 / 6.0, 0.01) < over(0.0, 0.019, 0.01));
    }

    /// Whatever leads within them, the limits come first: both of them, and
    /// loosened together.
    #[test]
    fn the_limits_come_before_the_priority() {
        for priority in [Shapes, Cuts] {
            let choose = |all: &[Score]| choose(all, 0.03, Global, priority);
            // No cut at all, but over the limit on the missized; and the best
            // shape, but over the cut's.
            let all = [
                score(0.0, 0.1, 0.04),
                score(0.11, 0.3, 0.03),
                score(0.12, 0.1, 0.0),
            ];
            assert_eq!(choose(&all), (1, Tier::Usual));
            // Twice the one and 1.3 times the other.
            let all = [
                score(0.0, 0.1, 0.061),
                score(0.142, 0.3, 0.06),
                score(0.144, 0.1, 0.0),
            ];
            assert_eq!(choose(&all), (1, Tier::Wider));
        }
        // With none within either, the priority alone.
        let all = [score(0.5, 0.1, 0.0), score(0.2, 0.9, 0.9)];
        assert_eq!(choose(&all, 0.03, Global, Shapes), (0, Tier::Any));
        assert_eq!(choose(&all, 0.03, Global, Cuts), (1, Tier::Any));
    }

    /// A shape that wants one orientation and a cut, always within its limit,
    /// that wants another at right angles to it.
    fn apart(q: Orientation) -> Score {
        let off = |target| 1.0 - along(q, target);
        score(0.1 * off(OTHER), 0.2 + 0.1 * off(TARGET), 0.0)
    }

    fn along(q: Orientation, target: [f64; 4]) -> f64 {
        let dot: f64 = q.quaternion().iter().zip(target).map(|(a, b)| a * b).sum();
        dot.abs()
    }

    /// The trials kept and the steps taken are those the priority likes. With
    /// the two wants at right angles, the best lies where their weights point:
    /// to true shapes 0.1 and 0.01, to fewest cuts 0.1 and 0.5.
    #[test]
    fn the_search_is_led_by_the_priority() {
        for (priority, weight) in [(Shapes, 0.1), (Cuts, 5.0)] {
            let options = SearchOptions {
                priority,
                trials: 2000,
                steps: vec![0.1, 0.1, 0.03, 0.03, 0.01, 0.003, 0.001, 0.001],
                ..small()
            };
            let (search, _) = run(options.clone(), apart);
            let ended = chains(&search);
            let best = ended.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
            let (to_shape, to_cut) = (0.1_f64, weight * 0.1);
            let want = to_shape / to_shape.hypot(to_cut);
            let got = along(best, TARGET);
            assert!((got - want).abs() < 0.02, "{priority:?}: {got} {want}");

            let (search, _) = run(
                SearchOptions {
                    steps: Vec::new(),
                    ..options
                },
                apart,
            );
            let merit = |q| {
                let s = apart(q);
                s.shape_excess + weight * s.cut
            };
            let least = (0..2000)
                .map(|i| merit(Rng::stream(3, Purpose::Trial, i).orientation()))
                .fold(f64::INFINITY, f64::min);
            let first = chains(&search)[0];
            assert!((first.1 - least).abs() < 1e-14, "{priority:?}: {first:?}");
        }
    }

    /// The Python takes the best shape within its limits, here its row 3, with
    /// a cut of 0.0894 and a shape of 0.23506. The cut counted at a tenth, row
    /// 25 is better: 0.0875 and 0.23524, together 0.243986 against 0.244001, as
    /// `NumPy` finds from the same file. The limits are the Python's.
    #[test]
    fn the_choice_is_the_pythons_but_for_the_cut() {
        let refined = metrics("solver/synthetic/tetra_refined_metrics.npy");
        let quats = read_f64("solver/synthetic/tetra_refined_quaternions.npy");
        let text = std::fs::read_to_string(repo_root().join("fixtures/solver/manifest.json"));
        let manifest: serde_json::Value = serde_json::from_str(&text.unwrap()).unwrap();
        let chosen = &manifest["synthetic"]["tetra-rect"];
        let (at, tier) = choose(&refined, 0.03, Global, Shapes);
        for (got, want) in quats.data[4 * 3..][..4].iter().zip(0..) {
            assert_eq!(*got, chosen["quaternion"][want].as_f64().unwrap());
        }
        assert_eq!(at, 25);
        let limits = &chosen["limits_used"];
        assert_eq!(tier.limits(0.03).0, limits["cut_max"].as_f64().unwrap());
        assert_eq!(tier.limits(0.03).1, limits["gross_max"].as_f64().unwrap());
    }

    #[test]
    fn the_tiers_are_tried_strictest_first() {
        assert_eq!(Tier::Usual.limits(0.03), (0.11, 0.03));
        assert!((Tier::Wider.limits(0.03).0 - 0.143).abs() < 1e-15);
        assert_eq!(Tier::Wider.limits(0.03).1, 0.06);
        assert_eq!(Tier::Any.limits(0.03), (1.0, 1.0));
        // A better shape outside the limits does not win.
        let all = [
            score(0.5, 0.1, 0.0),
            score(0.11, 0.3, 0.03),
            score(0.0, 0.4, 0.0),
        ];
        assert_eq!(choose(&all, 0.03, Global, Shapes), (1, Tier::Usual));
        // Both limits must hold.
        let all = [
            score(0.12, 0.1, 0.0),
            score(0.0, 0.1, 0.04),
            score(0.11, 0.3, 0.03),
        ];
        assert_eq!(choose(&all, 0.03, Global, Shapes), (2, Tier::Usual));
        let all = [score(0.5, 0.1, 0.0), score(0.12, 0.3, 0.04)];
        assert_eq!(choose(&all, 0.03, Global, Shapes), (1, Tier::Wider));
        let all = [score(0.5, 0.2, 0.0), score(0.6, 0.1, 0.9)];
        assert_eq!(choose(&all, 0.03, Global, Shapes), (1, Tier::Any));
        // The first of equals.
        let all = [
            score(0.0, 0.3, 0.0),
            score(0.0, 0.2, 0.0),
            score(0.0, 0.2, 0.0),
        ];
        assert_eq!(choose(&all, 0.03, Global, Shapes), (1, Tier::Usual));
    }

    fn small() -> SearchOptions {
        SearchOptions {
            frame: FrameChoice::Classic,
            seed: 3,
            max_missized: 0.03,
            missized_scope: MissizedScope::Global,
            priority: Shapes,
            trials: 200,
            keep: 4,
            steps: vec![0.1, 0.1, 0.03, 0.03, 0.01, 0.003],
            tries: 16,
            batch: 1000,
        }
    }

    const TARGET: [f64; 4] = [0.5, 0.5, -0.5, 0.5];

    /// A scorer with a known best: the shape is how far from [`TARGET`].
    fn towards(q: Orientation) -> Score {
        let dot: f64 = q.quaternion().iter().zip(TARGET).map(|(a, b)| a * b).sum();
        score(0.0, 1.0 - dot.abs(), 0.0)
    }

    /// Runs a search to its end, giving it, the orientations asked about and
    /// the sizes of the batches.
    fn run(options: SearchOptions, scorer: impl Fn(Orientation) -> Score) -> (Search, Vec<usize>) {
        let mut search = Search::new(options).unwrap();
        let mut sizes = Vec::new();
        let mut progress = 0.0;
        while let Some(batch) = search.next_batch() {
            let answers: Vec<Score> = batch.iter().map(|&q| scorer(q)).collect();
            sizes.push(batch.len());
            assert_eq!(search.ceilings().len(), answers.len());
            search.supply(&answers);
            // At once, or a search that never ends fills the memory.
            assert!(search.progress() > progress && search.progress() <= 1.0);
            progress = search.progress();
        }
        assert_eq!(progress, 1.0);
        (search, sizes)
    }

    fn chains(search: &Search) -> Vec<(Orientation, f64)> {
        let Stage::Done(chains) = &search.stage else {
            panic!("not done");
        };
        chains.iter().map(|c| (c.best, c.cost)).collect()
    }

    #[test]
    fn it_closes_on_the_best() {
        let (search, sizes) = run(small(), towards);
        assert_eq!(sizes, [200, 64, 64, 64, 64, 64, 64]);
        let chains = chains(&search);
        assert_eq!(chains.len(), 4);
        let best = chains.iter().map(|c| c.1).fold(1.0, f64::min);
        // Within about 0.4 degrees; the best trial alone is some 20 degrees off.
        assert!(best < 3e-5, "{best}");
    }

    #[test]
    fn the_batch_size_changes_nothing() {
        let (whole, _) = run(small(), towards);
        for batch in [1, 7, 64, 199] {
            let (split, sizes) = run(SearchOptions { batch, ..small() }, towards);
            assert!(sizes.iter().all(|&n| n <= batch && n > 0), "{batch}");
            assert_eq!(sizes.iter().sum::<usize>(), 200 + 4 * 16 * 6);
            assert_eq!(chains(&split), chains(&whole), "{batch}");
        }
    }

    #[test]
    fn the_seed_decides_the_orientations() {
        let first = |seed| {
            let mut search = Search::new(SearchOptions { seed, ..small() }).unwrap();
            search.next_batch().unwrap().to_vec()
        };
        assert_eq!(first(1), first(1));
        assert_ne!(first(1), first(2));
        assert_eq!(first(1)[5], Rng::stream(1, Purpose::Trial, 5).orientation());
    }

    #[test]
    fn the_best_trials_are_refined_earliest_first() {
        // No refinement, so the chains are the trials kept. Costs in coarse
        // steps, so that many are equal.
        let coarse = |q: Orientation| score(0.0, (towards(q).shape_excess * 4.0).floor(), 0.0);
        let options = SearchOptions {
            steps: Vec::new(),
            batch: 30,
            keep: 9,
            ..small()
        };
        let mut want: Vec<(Orientation, f64)> = (0..200)
            .map(|i| Rng::stream(3, Purpose::Trial, i).orientation())
            .map(|q| (q, coarse(q).shape_excess))
            .collect();
        // Stable, so equals stay in order.
        want.sort_by(|a, b| a.1.total_cmp(&b.1));
        want.truncate(9);
        let (search, _) = run(options, coarse);
        assert_eq!(chains(&search), want);
    }

    #[test]
    fn no_more_are_kept_than_were_tried() {
        let options = SearchOptions {
            trials: 3,
            keep: 8,
            ..small()
        };
        let (search, sizes) = run(options, towards);
        assert_eq!(chains(&search).len(), 3);
        assert_eq!(sizes[..2], [3, 48]);
    }

    #[test]
    fn a_chain_moves_to_the_best_of_its_tries_if_that_is_better() {
        let options = SearchOptions {
            trials: 2,
            keep: 2,
            tries: 4,
            steps: vec![0.1, 0.1],
            ..small()
        };
        let mut search = Search::new(options).unwrap();
        let flat = |cost: &[f64]| cost.iter().map(|&c| score(0.0, c, 0.0)).collect::<Vec<_>>();
        let trials = search.next_batch().unwrap().to_vec();
        assert_eq!(search.ceilings(), [f64::INFINITY; 2]);
        search.supply(&flat(&[0.5, 0.25]));
        // The second trial is the better, so its chain comes first.
        let first = search.next_batch().unwrap().to_vec();
        assert_eq!(first.len(), 8);
        assert_eq!(
            search.ceilings(),
            [0.25, 0.25, 0.25, 0.25, 0.5, 0.5, 0.5, 0.5]
        );
        // Chain 0: nothing better, equal included. Chain 1: the third is best.
        search.supply(&flat(&[0.25, 0.3, 0.4, 0.5, 0.45, 0.5, 0.1, 0.2]));
        let second = search.next_batch().unwrap().to_vec();
        assert_eq!(
            search.ceilings(),
            [0.25, 0.25, 0.25, 0.25, 0.1, 0.1, 0.1, 0.1]
        );
        // Each round starts from where the chain now is, with its own numbers
        // carried on.
        let mut rng = Rng::stream(3, Purpose::Chain, 1);
        let from_start: Vec<_> = (0..4).map(|_| rng.near(trials[0], 0.1)).collect();
        assert_eq!(first[4..], from_start);
        let from_moved: Vec<_> = (0..4).map(|_| rng.near(first[6], 0.1)).collect();
        assert_eq!(second[4..], from_moved);
        search.supply(&flat(&[0.9; 8]));
        assert_eq!(search.next_batch(), None);
        assert_eq!(chains(&search), [(trials[1], 0.25), (first[6], 0.1)]);
    }

    #[test]
    fn trials_after_the_first_have_the_worst_kept_to_beat() {
        let options = SearchOptions {
            batch: 3,
            keep: 2,
            ..small()
        };
        let mut search = Search::new(options).unwrap();
        search.next_batch().unwrap();
        assert_eq!(search.ceilings(), [f64::INFINITY; 3]);
        search.supply(&[
            score(0.0, 0.7, 0.0),
            score(0.0, 0.2, 0.0),
            score(0.0, 0.4, 0.0),
        ]);
        search.next_batch().unwrap();
        assert_eq!(search.ceilings(), [0.4; 3]);
    }

    #[test]
    fn a_batch_stands_until_it_is_scored() {
        let mut search = Search::new(small()).unwrap();
        assert_eq!(search.ceilings(), [] as [f64; 0]);
        let batch = search.next_batch().unwrap().to_vec();
        assert_eq!(search.next_batch().unwrap(), batch);
        assert_eq!(search.progress(), 0.0);
    }

    #[test]
    #[should_panic(expected = "a score is wanted")]
    fn too_few_scores_are_refused() {
        let mut search = Search::new(small()).unwrap();
        search.next_batch();
        search.supply(&[score(0.0, 0.0, 0.0)]);
    }

    #[test]
    #[should_panic(expected = "a score is wanted")]
    fn scores_nobody_asked_for_are_refused() {
        Search::new(small()).unwrap().supply(&[]);
    }

    #[test]
    fn options_with_nothing_to_do_are_refused() {
        let good = small();
        for bad in [
            SearchOptions {
                trials: 0,
                ..good.clone()
            },
            SearchOptions {
                keep: 0,
                ..good.clone()
            },
            SearchOptions {
                tries: 0,
                ..good.clone()
            },
            SearchOptions {
                batch: 0,
                ..good.clone()
            },
            SearchOptions {
                steps: vec![0.1, 0.0],
                ..good.clone()
            },
            SearchOptions {
                steps: vec![-0.1],
                ..good.clone()
            },
            SearchOptions {
                steps: vec![f64::NAN],
                ..good.clone()
            },
            SearchOptions {
                steps: vec![f64::INFINITY],
                ..good.clone()
            },
        ] {
            assert_eq!(
                Search::new(bad.clone()).err(),
                Some(SolveError::Options),
                "{bad:?}"
            );
        }
        for (max_missized, ok) in [
            (0.0, false),
            (-0.1, false),
            (f64::NAN, false),
            (1.000_001, false),
            (1.0, true),
            (1e-6, true),
        ] {
            let options = SearchOptions {
                max_missized,
                ..good.clone()
            };
            assert_eq!(Search::new(options).is_ok(), ok, "{max_missized}");
        }
        assert!(Search::new(good).is_ok());
    }

    #[test]
    fn the_default_is_forty_thousand_trials_and_32_chains() {
        let o = SearchOptions::default();
        assert_eq!((o.seed, o.trials, o.keep), (0, 40_000, 32));
        assert_eq!((o.missized_scope, o.priority), (Local, Shapes));
        assert_eq!(o.max_missized.to_bits(), 0.09_f64.to_bits());
        assert!(Search::new(o).is_ok());
    }

    /// 9% of the worst area, or 3% of all the land, each listed with the name
    /// that files and the command line know it by.
    #[test]
    fn each_share_has_its_name_and_default_limit() {
        let shares = MissizedScope::ALL.map(|of| (of.name(), of.default_limit()));
        assert_eq!(shares, [("local", 0.09), ("global", 0.03)]);
        assert_eq!(MissizedScope::ALL[0], MissizedScope::default());
        assert_eq!(Priority::ALL.map(Priority::name), ["shapes", "cuts"]);
        assert_eq!(Priority::ALL[0], Priority::default());
    }

    const OTHER: [f64; 4] = [0.5, -0.5, 0.5, 0.5];

    /// A classic cut that wants one orientation, a wide one that wants another.
    fn both(q: Orientation) -> (Score, f64) {
        let off = |target: [f64; 4]| {
            let dot: f64 = q.quaternion().iter().zip(target).map(|(a, b)| a * b).sum();
            1.0 - dot.abs()
        };
        let shape = 0.2 + 0.01 * q.quaternion()[0].abs();
        // The wide cut is never little, so that the two lists take in costs
        // far apart.
        (score(off(TARGET), shape, 0.0), 0.13 + off(OTHER))
    }

    /// Runs a search to its end against [`both`], giving what each chain ended
    /// with and what each batch wanted. With `stop`, gives up on what is over
    /// its ceiling as the solver does.
    fn run_both(options: SearchOptions, stop: bool) -> (Vec<(bool, [u64; 4])>, Vec<FrameChoice>) {
        let mut search = Search::new(options).unwrap();
        let mut wanted = Vec::new();
        let mut done = 0.0;
        while let Some(batch) = search.next_batch() {
            let batch = batch.to_vec();
            let frames = search.wants();
            wanted.push(frames);
            let (mut scores, mut wide) = (Vec::new(), Vec::new());
            for (&q, &ceiling) in batch.iter().zip(search.ceilings()) {
                let (mut classic, across) = both(q);
                let least = match frames {
                    FrameChoice::Auto => classic.cut.min(across),
                    FrameChoice::Classic => classic.cut,
                    FrameChoice::Wide => across,
                };
                if frames == FrameChoice::Wide {
                    classic.cut = across;
                }
                if stop && cost(score(least, 0.0, 0.0), 0.03, Global, Shapes) > ceiling {
                    classic = score(classic.cut, 0.0, 0.0);
                }
                scores.push(classic);
                wide.push(across);
            }
            if frames == FrameChoice::Auto {
                search.supply_both(&scores, &wide);
            } else {
                search.supply(&scores);
            }
            assert!(search.progress() > done && search.progress() <= 1.0);
            done = search.progress();
        }
        assert_eq!(done, 1.0);
        let Stage::Done(chains) = search.stage else {
            panic!("over");
        };
        let chains = chains
            .iter()
            .map(|c| (c.wide, c.best.quaternion().map(f64::to_bits)))
            .collect();
        (chains, wanted)
    }

    /// Searching both gives the chains that searching each alone gives, in
    /// whatever batches.
    #[test]
    fn a_search_of_both_is_the_two_searches() {
        let held = |frame, batch| SearchOptions {
            frame,
            batch,
            ..small()
        };
        let (classic, asked) = run_both(held(FrameChoice::Classic, 1000), false);
        assert!(asked.iter().all(|&f| f == FrameChoice::Classic));
        assert!(classic.iter().all(|c| !c.0));
        let (across, asked) = run_both(held(FrameChoice::Wide, 1000), false);
        assert!(asked.iter().all(|&f| f == FrameChoice::Wide));
        assert!(across.iter().all(|c| c.0));
        let want: Vec<_> = classic.into_iter().chain(across).collect();
        for batch in [7, 64, 1000, usize::MAX] {
            for stop in [false, true] {
                let (got, asked) = run_both(held(FrameChoice::Auto, batch), stop);
                assert_eq!(got, want, "{batch} {stop}");
                let mut order = asked.clone();
                order.dedup();
                // Both together, then round by round one and then the other.
                let mut turns = vec![FrameChoice::Auto];
                for _ in &small().steps {
                    turns.extend([FrameChoice::Classic, FrameChoice::Wide]);
                }
                assert_eq!(order, turns, "{batch}");
            }
        }
    }

    #[test]
    #[should_panic(expected = "wants the scores of both frames")]
    fn a_batch_for_both_wants_two_cuts() {
        let mut search = Search::new(SearchOptions {
            frame: FrameChoice::Auto,
            ..small()
        })
        .unwrap();
        let n = search.next_batch().unwrap().len();
        search.supply(&vec![score(0.0, 0.0, 0.0); n]);
    }

    #[test]
    #[should_panic(expected = "a cut of each frame")]
    fn a_batch_for_one_frame_wants_one_cut() {
        let mut search = Search::new(small()).unwrap();
        let n = search.next_batch().unwrap().len();
        search.supply_both(&vec![score(0.0, 0.0, 0.0); n], &vec![0.0; n]);
    }

    #[test]
    #[should_panic(expected = "a cut of each frame")]
    fn every_orientation_of_a_batch_for_both_wants_its_wide_cut() {
        let mut search = Search::new(SearchOptions {
            frame: FrameChoice::Auto,
            ..small()
        })
        .unwrap();
        let n = search.next_batch().unwrap().len();
        search.supply_both(&vec![score(0.0, 0.0, 0.0); n], &vec![0.0; n - 1]);
    }
}
