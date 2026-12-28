//! The search: random orientations, the best of them refined by steps that
//! shrink, and the choice among what comes out. It does no scoring itself. It
//! hands out batches of orientations and is given their scores, so that a
//! scorer may take its time, as a graphics card's does.

use std::ops::Range;

use super::random::{Purpose, Rng};
use super::{Score, SolveError, Solver};
use crate::Orientation;

/// The most of the cut's length that may cross land, and the most of the land,
/// by its area on the globe, that may be grossly the wrong size, before the
/// search has to make do. Of the test worlds only Vesper has had nothing within
/// both: with 3% mis-sized it cuts about 14%, and at 11% it has 4% or so.
const CUT_MAX: f64 = 0.11;
const MISSCALED_MAX: f64 = 0.03;

/// How far within the mis-sized limit the search aims. It ends where its few
/// samples flatter it most, and what is over the limit on finer ones is thrown
/// out. On the test worlds the two differ by about 0.1 of a percent in the
/// middle of ten seeds. Aiming at the limit itself gained up to 1.2% of shape
/// and lost up to a point of cut. The cut's limit needs no margin.
const MARGIN: f64 = 0.005;

/// What the share of the cut on land counts for beside the shape, within the
/// limits as well as beyond them: a person sees a continent torn in two long
/// before shapes a little worse. A point of the border taken off land is worth
/// 0.001 of shape, some 0.4% of it. On the test worlds, over ten seeds, this
/// takes the cut from 10% of the border to none on synth-labelled and under 1%
/// on Earth, and from 11% to 7% on synth-political, for at most 2.6% of shape.
/// At 0.07 synth-labelled keeps 8%; at 0.15 synth-parchment pays 2% more.
const CUT_WEIGHT: f64 = 0.1;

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

    /// The most `cut` and `misscaled` this tier allows.
    #[must_use]
    pub fn limits(self) -> (f64, f64) {
        match self {
            Self::Usual => (CUT_MAX, MISSCALED_MAX),
            Self::Wider => (CUT_MAX * 1.3, MISSCALED_MAX * 2.0),
            Self::Any => (1.0, 1.0),
        }
    }

    fn holds(self, score: Score) -> bool {
        let (cut, misscaled) = self.limits();
        score.cut <= cut && score.misscaled <= misscaled
    }
}

/// What the cut adds to the shape: see [`CUT_WEIGHT`].
fn torn(score: Score) -> f64 {
    CUT_WEIGHT * score.cut
}

/// What refinement descends: the shape and the cut, and dearly for going over a
/// limit. An orientation usually has to pass through forbidden ground to reach
/// the good. A score of the cut alone, the rest zero, costs no more than the
/// whole score, which lets a scorer stop early.
pub(super) fn cost(score: Score) -> f64 {
    torn(score) + penalised(score, MISSCALED_MAX - MARGIN)
}

/// The shape, and dearly for more cut than allowed or more than
/// `most_misscaled` of the land mis-sized.
fn penalised(score: Score, most_misscaled: f64) -> f64 {
    score.shape_excess
        + 20.0 * (score.cut - CUT_MAX).max(0.0)
        + 6.0 * (score.misscaled - most_misscaled).max(0.0)
}

/// The least of shape and cut together among those within the strictest limits
/// that any are, the first of equals. Returns its place in `scores`, which must
/// not be empty.
fn choose(scores: &[Score]) -> (usize, Tier) {
    for tier in Tier::ALL {
        let within = scores.iter().enumerate().filter(|(_, s)| tier.holds(**s));
        let merit = |s: &Score| s.shape_excess + torn(*s);
        let best = within.min_by(|a, b| merit(a.1).total_cmp(&merit(b.1)));
        if let Some((at, _)) = best {
            return (at, tier);
        }
    }
    // Unreachable for true scores, which are all within the last tier.
    (0, Tier::Any)
}

/// How hard to search.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchOptions {
    /// Which random numbers: the same seed gives the same answer.
    pub seed: u64,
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
            seed: 0,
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
    /// Scored exactly.
    pub score: Score,
    pub tier: Tier,
}

#[derive(Clone, Debug)]
struct Chain {
    best: Orientation,
    cost: f64,
    rng: Rng,
}

#[derive(Clone, Debug)]
enum Stage {
    /// Scoring the random orientations: those of `asked` are out.
    Trials {
        asked: Range<u32>,
        /// The best so far as `(cost, trial)`, best first.
        best: Vec<(f64, u32)>,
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

/// A search under way. Ask for [`next_batch`](Self::next_batch), score it,
/// [`supply`](Self::supply) the scores, until there is no batch left, and then
/// [`finish`](Self::finish). Dropping it cancels it.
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
    /// or a step is not a positive number.
    pub fn new(options: SearchOptions) -> Result<Self, SolveError> {
        if options.trials == 0 || options.keep == 0 || options.tries == 0 || options.batch == 0 {
            return Err(SolveError::Options);
        }
        if !options.steps.iter().all(|&s| s > 0.0 && s.is_finite()) {
            return Err(SolveError::Options);
        }
        Ok(Self {
            options,
            stage: Stage::Trials {
                asked: 0..0,
                best: Vec::new(),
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
                    let worst = best.get(self.options.keep - 1);
                    let ceiling = worst.map_or(f64::INFINITY, |&(cost, _)| cost);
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
                    let rest = &proposals[costs.len()..];
                    self.batch = rest[..rest.len().min(size)].to_vec();
                    let tries = self.options.tries as usize;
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

    /// For each orientation of the batch that is out, the cost it has to beat
    /// to matter. A scorer may give up on one as soon as its cut alone puts it
    /// over, and report only the cut, the rest as zero: see
    /// [`Solver::score_batch`]. A scorer may as well score it all.
    #[must_use]
    pub fn ceilings(&self) -> &[f64] {
        &self.ceilings[..self.batch.len()]
    }

    /// Takes the scores of the batch that is out, in its order.
    ///
    /// # Panics
    ///
    /// If there is not a score for each orientation of the batch, or no batch
    /// is out.
    pub fn supply(&mut self, scores: &[Score]) {
        assert!(
            !self.batch.is_empty() && scores.len() == self.batch.len(),
            "a score is wanted for each orientation of the batch"
        );
        self.batch.clear();
        self.scored += scores.len() as u64;
        match &mut self.stage {
            Stage::Trials { asked, best } => {
                let keep = self.options.keep;
                for (trial, &score) in asked.clone().zip(scores) {
                    let cost = cost(score);
                    // After any that cost the same: the earlier trial wins.
                    let at = best.partition_point(|&(c, _)| c <= cost);
                    if at < keep {
                        best.truncate(keep - 1);
                        best.insert(at, (cost, trial));
                    }
                }
                if asked.end == self.options.trials {
                    let chains = (0u32..)
                        .zip(std::mem::take(best))
                        .map(|(chain, (cost, trial))| Chain {
                            best: self.trial(trial),
                            cost,
                            rng: Rng::stream(self.options.seed, Purpose::Chain, chain),
                        })
                        .collect();
                    self.round(chains, 0);
                }
            }
            Stage::Refine {
                chains,
                round,
                proposals,
                costs,
            } => {
                costs.extend(scores.iter().map(|&s| cost(s)));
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
        let chains = o.keep.min(o.trials as usize) as u64;
        let all = u64::from(o.trials) + chains * u64::from(o.tries) * o.steps.len() as u64;
        self.scored as f64 / all as f64
    }

    /// Scores what the refinement arrived at exactly, and chooses. `judge`
    /// should be a solver of the same mask on [`Samples::dense`]: the choice,
    /// the tier and the score given are its own. `None` if the search is not
    /// over.
    ///
    /// [`Samples::dense`]: super::Samples::dense
    #[must_use]
    pub fn finish(self, judge: &Solver) -> Option<Solution> {
        let Stage::Done(chains) = self.stage else {
            return None;
        };
        let bests: Vec<Orientation> = chains.iter().map(|c| c.best).collect();
        let scores = judge.score_each(&bests);
        let (at, tier) = choose(&scores);
        Some(Solution {
            orientation: chains[at].best,
            score: scores[at],
            tier,
        })
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "these results are exact")]
mod tests {
    use proptest::{prop_assert, proptest};

    use super::*;
    use crate::tetra::mesh_support::{read_f64, repo_root};

    fn score(cut: f64, shape_excess: f64, misscaled: f64) -> Score {
        Score {
            cut,
            shape_excess,
            misscaled,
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
            assert!((penalised(s, 0.03) - want).abs() < 1e-14, "{s:?}");
        }
    }

    #[test]
    fn the_cut_always_costs_and_going_over_a_limit_costs_more() {
        assert_eq!(cost(score(0.0, 0.25, 0.0)), 0.25);
        // A tenth of the cut, within the limit.
        assert!((cost(score(0.05, 0.25, 0.0)) - 0.255).abs() < 1e-14);
        assert!((cost(score(0.11, 0.25, 0.0)) - 0.261).abs() < 1e-14);
        // And 20 for each of what is over it.
        assert!((cost(score(0.21, 0.25, 0.0)) - 2.271).abs() < 1e-14);
        // The mis-sized start to cost half a percent short of their limit.
        assert!((cost(score(0.0, 0.25, 0.025)) - 0.25).abs() < 1e-14);
        assert!((cost(score(0.0, 0.25, 0.125)) - 0.85).abs() < 1e-14);
    }

    proptest! {
        /// What a scorer may stop at, the cost of the cut alone, is never more
        /// than the cost of the whole score.
        #[test]
        fn the_cut_alone_never_costs_more_than_the_whole(
            cut in 0.0..=1.0_f64,
            shape in 0.0..10.0_f64,
            misscaled in 0.0..=1.0_f64,
        ) {
            prop_assert!(cost(score(cut, 0.0, 0.0)) <= cost(score(cut, shape, misscaled)));
        }
    }

    #[test]
    fn a_little_shape_is_given_for_fewer_cuts() {
        let chosen = |shape| choose(&[score(0.10, 0.300, 0.0), score(0.05, shape, 0.0)]).0;
        // Half the cut less is worth up to 0.005 of shape.
        assert_eq!(chosen(0.3049), 1);
        assert_eq!(chosen(0.3051), 0);
        // The limits still come first.
        let all = [score(0.12, 0.2, 0.0), score(0.11, 0.3, 0.0)];
        assert_eq!(choose(&all), (1, Tier::Usual));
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
        let (at, tier) = choose(&refined);
        for (got, want) in quats.data[4 * 3..][..4].iter().zip(0..) {
            assert_eq!(*got, chosen["quaternion"][want].as_f64().unwrap());
        }
        assert_eq!(at, 25);
        let limits = &chosen["limits_used"];
        assert_eq!(tier.limits().0, limits["cut_max"].as_f64().unwrap());
        assert_eq!(tier.limits().1, limits["gross_max"].as_f64().unwrap());
    }

    #[test]
    fn the_tiers_are_tried_strictest_first() {
        assert_eq!(Tier::Usual.limits(), (0.11, 0.03));
        assert!((Tier::Wider.limits().0 - 0.143).abs() < 1e-15);
        assert_eq!(Tier::Wider.limits().1, 0.06);
        assert_eq!(Tier::Any.limits(), (1.0, 1.0));
        // A better shape outside the limits does not win.
        let all = [
            score(0.5, 0.1, 0.0),
            score(0.11, 0.3, 0.03),
            score(0.0, 0.4, 0.0),
        ];
        assert_eq!(choose(&all), (1, Tier::Usual));
        // Both limits must hold.
        let all = [
            score(0.12, 0.1, 0.0),
            score(0.0, 0.1, 0.04),
            score(0.11, 0.3, 0.03),
        ];
        assert_eq!(choose(&all), (2, Tier::Usual));
        let all = [score(0.5, 0.1, 0.0), score(0.12, 0.3, 0.04)];
        assert_eq!(choose(&all), (1, Tier::Wider));
        let all = [score(0.5, 0.2, 0.0), score(0.6, 0.1, 0.9)];
        assert_eq!(choose(&all), (1, Tier::Any));
        // The first of equals.
        let all = [
            score(0.0, 0.3, 0.0),
            score(0.0, 0.2, 0.0),
            score(0.0, 0.2, 0.0),
        ];
        assert_eq!(choose(&all), (1, Tier::Usual));
    }

    fn small() -> SearchOptions {
        SearchOptions {
            seed: 3,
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
        assert!(search.ceilings().is_empty());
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
        assert!(Search::new(good).is_ok());
    }

    #[test]
    fn the_default_is_forty_thousand_trials_and_32_chains() {
        let o = SearchOptions::default();
        assert_eq!((o.seed, o.trials, o.keep), (0, 40_000, 32));
        assert!(Search::new(o).is_ok());
    }
}
