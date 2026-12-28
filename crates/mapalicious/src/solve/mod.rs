//! Finding the orientation that keeps land off the map's cuts and out of its
//! distortion.

mod dymaxion;
pub(crate) mod lookup;
mod random;
mod samples;
mod search;

use std::fmt;

#[cfg(feature = "rayon")]
use rayon::prelude::*;

pub use dymaxion::{DymaxionOptions, DymaxionSearch, DymaxionSolution, solve_dymaxion};
use lookup::Lookup;
pub use samples::{BadSamples, PackedSamples, Samples};
pub use search::{FrameChoice, MissizedOf, Priority, Search, SearchOptions, Solution, Tier};

use crate::report::fixed;
use crate::{Frame, LandMask, Orientation, Slide, lonlat_from_vector};

/// The least of the globe that must be land, and that must be sea, for there to
/// be anything to choose between orientations.
const LEAST: f64 = 0.001;

/// How good an orientation is. Less is better in all three.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Score {
    /// The share of the map's border that is land.
    pub cut: f64,
    /// How far shapes on land are from true, on average by area of the globe.
    pub shape_excess: f64,
    /// The share of the land, by area of the globe, that is grossly the wrong
    /// size.
    pub misscaled: f64,
    /// The grossly mis-sized land of the worst patch of the globe the size of
    /// South America, as a share of the patch and not of the land in it.
    pub misscaled_patch: f64,
}

impl Score {
    /// The share that a limit on mis-sized land is on.
    #[must_use]
    pub fn missized(self, of: MissizedOf) -> f64 {
        match of {
            MissizedOf::Land => self.misscaled,
            MissizedOf::Patch => self.misscaled_patch,
        }
    }
}

/// Why there is no solving.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SolveError {
    /// Hardly any of the globe, this share of it, is land.
    NoLand(f64),
    /// Hardly any of the globe is sea; this share of it is land.
    NoSea(f64),
    /// [`SearchOptions`] or [`DymaxionOptions`] with nothing to do, or a step
    /// that is no step.
    Options,
    /// The wide frame asked for of samples without its border: see
    /// [`Samples::has_wide`].
    NoWide,
}

impl fmt::Display for SolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLand(land) => write!(
                f,
                "there is nothing to solve for: hardly any of the globe is land ({}%)",
                fixed(land * 100.0, 3)
            ),
            Self::NoSea(land) => write!(
                f,
                "there is nothing to solve for: hardly any of the globe is sea ({}% is land)",
                fixed(land * 100.0, 3)
            ),
            Self::Options => f.write_str("the search options leave nothing to do"),
            Self::NoWide => f.write_str("the samples have nothing of the wide frame"),
        }
    }
}

impl std::error::Error for SolveError {}

impl SolveError {
    /// Refuses a world that leaves nothing to choose between.
    pub(crate) fn check(mask: &LandMask) -> Result<(), Self> {
        let land = mask.land_fraction();
        if land < LEAST {
            return Err(Self::NoLand(land));
        }
        if land > 1.0 - LEAST {
            return Err(Self::NoSea(land));
        }
        Ok(())
    }
}

fn turn(m: &[[f64; 3]; 3], v: &[f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// Whether a cut of this much alone costs more than `ceiling`, whatever the
/// rest.
fn too_dear(cut: f64, ceiling: f64, priority: Priority) -> bool {
    let least = Score {
        cut,
        shape_excess: 0.0,
        misscaled: 0.0,
        misscaled_patch: 0.0,
    };
    // Nothing is mis-sized, so whatever the limit on that, none of it is over.
    search::cost(least, 1.0, MissizedOf::Land, priority) > ceiling
}

/// Scores orientations of one world's mask.
#[derive(Clone, Debug)]
pub struct Solver<'a> {
    mask: &'a LandMask,
    samples: &'a Samples,
    lookup: Lookup,
}

impl<'a> Solver<'a> {
    /// # Errors
    ///
    /// [`SolveError::NoLand`] or [`SolveError::NoSea`] if less than 0.1% of the
    /// globe is one or the other.
    pub fn new(mask: &'a LandMask, samples: &'a Samples) -> Result<Self, SolveError> {
        SolveError::check(mask)?;
        Ok(Self {
            mask,
            samples,
            lookup: Lookup::new(mask),
        })
    }

    /// The samples the scores are taken over.
    #[must_use]
    pub fn samples(&self) -> &'a Samples {
        self.samples
    }

    /// The score of an orientation in the classic frame, each sample looked up
    /// as [`LandMask::at`] does.
    #[must_use]
    pub fn score(&self, q: Orientation) -> Score {
        let classic = FrameChoice::Classic;
        let ceiling = (f64::INFINITY, Priority::default());
        self.evaluate(q, ceiling, classic, |v| self.at(v), |_, _| None)
            .0
    }

    /// [`score`](Self::score) in the wide frame, at whichever of the samples'
    /// slides cuts through least land, which is returned too. `None` if the
    /// samples have nothing of that frame.
    #[must_use]
    pub fn score_wide(&self, q: Orientation) -> Option<(Score, Slide)> {
        self.samples.judge().map(|judge| (judge.0)(self, q))
    }

    /// What [`score_wide`](Self::score_wide) does, of samples that have a wide
    /// border.
    fn judge_wide(&self, q: Orientation) -> (Score, Slide) {
        // A judge has hundreds of thousands of samples of the slides, so land
        // is looked up the quick way where that is sure to give the same.
        let is_land = |v| self.lookup.surely(v).unwrap_or_else(|| self.at(v));
        // With no ceiling, the priority changes nothing.
        let any = Priority::default();
        let across = |m: &[[f64; 3]; 3], ceiling: f64| self.across(m, ceiling, any, is_land);
        let wide = FrameChoice::Wide;
        let ceiling = (f64::INFINITY, any);
        let (score, _, slide) = self.evaluate(q, ceiling, wide, is_land, across);
        (score, slide)
    }

    /// The wide frame's least cut with the globe turned by `m`, and the slide.
    /// The slides are not tried if the long sides alone cost more than
    /// `ceiling`.
    fn across(
        &self,
        m: &[[f64; 3]; 3],
        ceiling: f64,
        priority: Priority,
        is_land: impl Fn([f64; 3]) -> bool,
    ) -> Option<(f64, Slide)> {
        self.samples.wide_cut(
            |v| is_land(turn(m, v)),
            |cut| too_dear(cut, ceiling, priority),
        )
    }

    fn at(&self, v: [f64; 3]) -> bool {
        let (lon, lat) = lonlat_from_vector(v);
        self.mask.at(lon, lat)
    }

    /// The scores of a [`Search`]'s batch, in order, on rayon's threads with
    /// the `rayon` feature. Each has a ceiling: an orientation whose cut alone
    /// shows that it costs more, to a search of this `priority`, has only its
    /// cut scored, and the rest given as zero. An infinite ceiling has
    /// everything scored.
    ///
    /// Land is found straight from the vectors, so a sample within rounding of
    /// a pixel's edge may fall the other side of it than in
    /// [`score`](Self::score).
    ///
    /// # Panics
    ///
    /// If there is not a ceiling for each orientation.
    #[must_use]
    pub fn score_batch(
        &self,
        batch: &[Orientation],
        ceilings: &[f64],
        priority: Priority,
    ) -> Vec<Score> {
        let scored = self.batch(batch, ceilings, priority, FrameChoice::Classic);
        scored.into_iter().map(|(score, ..)| score).collect()
    }

    /// [`evaluate`](Self::evaluate) of each, quickly.
    fn batch(
        &self,
        batch: &[Orientation],
        ceilings: &[f64],
        priority: Priority,
        frames: FrameChoice,
    ) -> Vec<(Score, f64, Slide)> {
        assert_eq!(batch.len(), ceilings.len(), "a ceiling for each");
        let quickly = |(&q, &ceiling): (&Orientation, &f64)| {
            let is_land = |v| self.lookup.is_land(v);
            let across =
                |m: &[[f64; 3]; 3], ceiling: f64| self.across(m, ceiling, priority, is_land);
            self.evaluate(q, (ceiling, priority), frames, is_land, across)
        };
        #[cfg(feature = "rayon")]
        let each = batch.par_iter().zip(ceilings.par_iter());
        #[cfg(not(feature = "rayon"))]
        let each = batch.iter().zip(ceilings);
        each.map(quickly).collect()
    }

    /// The exact score of each, in the wide frame where so marked, and the
    /// frame, in order, on rayon's threads with the `rayon` feature. `None` if
    /// the wide frame is wanted and there are no samples of it.
    fn score_each(&self, orientations: &[(bool, Orientation)]) -> Option<Vec<(Score, Frame)>> {
        #[cfg(feature = "rayon")]
        let each = orientations.par_iter();
        #[cfg(not(feature = "rayon"))]
        let each = orientations.iter();
        let judge = self.samples.judge();
        if judge.is_none() && orientations.iter().any(|&(wide, _)| wide) {
            return None;
        }
        let each = each.map(|&(wide, q)| match judge {
            Some(judge) if wide => {
                let (score, slide) = (judge.0)(self, q);
                (score, Frame::Wide(slide))
            }
            _ => (self.score(q), Frame::Classic),
        });
        Some(each.collect())
    }

    /// The score for `frames`: the cut is that frame's, and for both the
    /// classic one's, with the wide one's after it. The slide is where the wide
    /// frame cuts least. If each frame's cut alone costs more than `ceiling`,
    /// the rest is left as zero.
    #[allow(clippy::cast_precision_loss, reason = "counts of samples")]
    fn evaluate(
        &self,
        q: Orientation,
        (ceiling, priority): (f64, Priority),
        frames: FrameChoice,
        is_land: impl Fn([f64; 3]) -> bool,
        // [`across`](Self::across), passed in so that only those who want the
        // wide frame have its code.
        across: impl Fn(&[[f64; 3]; 3], f64) -> Option<(f64, Slide)>,
    ) -> (Score, f64, Slide) {
        let m = q.matrix();
        let turned = |v: &[f64; 3]| turn(&m, v);
        let s = self.samples;
        let [classic, wide] = frames.holds();
        let score = |cut| Score {
            cut,
            shape_excess: 0.0,
            misscaled: 0.0,
            misscaled_patch: 0.0,
        };
        let torn = if classic {
            let torn = s.border().iter().filter(|v| is_land(turned(v))).count();
            Some(torn as f64 / s.border().len() as f64)
        } else {
            None
        };
        let across = if wide { across(&m, ceiling) } else { None };
        let slide = across.map_or_else(Slide::default, |(_, slide)| slide);
        let across = across.map(|(cut, _)| cut);
        // The cut that is returned as the score's, and the other.
        let cut = torn.or(across).unwrap_or(0.0);
        let other = across.unwrap_or(0.0);
        if too_dear(cut.min(across.unwrap_or(cut)), ceiling, priority) {
            return (score(cut), other, slide);
        }

        let (mut land, mut shape, mut misscaled) = (0.0, 0.0, 0.0);
        // The mis-sized land nearest each corner of the tetrahedron.
        let mut corners = [0.0; 4];
        let each = s.interior().iter().zip(s.globe());
        let marks = s.excess().iter().zip(s.misscaled().iter().zip(s.corner()));
        for ((v, &globe), (&excess, (&wrong, &corner))) in each.zip(marks) {
            if is_land(turned(v)) {
                land += globe;
                shape += globe * excess;
                if wrong {
                    misscaled += globe;
                    corners[usize::from(corner)] += globe;
                }
            }
        }
        // Islands can fall between all the samples: then none of them is
        // distorted.
        let per = if land > 0.0 { land.recip() } else { 0.0 };
        let whole = Score {
            cut,
            shape_excess: shape * per,
            misscaled: misscaled * per,
            misscaled_patch: corners.into_iter().fold(0.0, f64::max) / s.patch(),
        };
        (whole, other, slide)
    }

    /// Runs a whole search, telling `progress` the share of it done after each
    /// batch. The search steers by this solver's samples; `judge`, which should
    /// be [`Samples::dense`], then chooses among what it arrived at and gives
    /// the score and tier.
    ///
    /// [`FrameChoice::Auto`] takes what the samples have: without the wide
    /// frame's border it is the classic frame.
    ///
    /// # Errors
    ///
    /// [`SolveError::Options`], as [`Search::new`], or [`SolveError::NoWide`]
    /// if the wide frame is to be searched and `samples` or `judge` has nothing
    /// of it.
    ///
    /// # Panics
    ///
    /// Never: the search is run to its end.
    pub fn solve(
        &self,
        options: SearchOptions,
        judge: &Samples,
        mut progress: impl FnMut(f64),
    ) -> Result<Solution, SolveError> {
        let mut options = options;
        let has_wide = self.samples.has_wide() && judge.has_wide();
        match options.frame {
            FrameChoice::Auto if !has_wide => options.frame = FrameChoice::Classic,
            FrameChoice::Wide if !has_wide => return Err(SolveError::NoWide),
            _ => {}
        }
        let priority = options.priority;
        let mut search = Search::new(options)?;
        while let Some(batch) = search.next_batch() {
            let batch = batch.to_vec();
            let frames = search.wants();
            let found = self.batch(&batch, search.ceilings(), priority, frames);
            let scores: Vec<Score> = found.iter().map(|&(score, ..)| score).collect();
            if frames == FrameChoice::Auto {
                let wide: Vec<f64> = found.iter().map(|&(_, wide, _)| wide).collect();
                search.supply_both(&scores, &wide);
            } else {
                search.supply(&scores);
            }
            progress(search.progress());
        }
        let judge = Solver {
            mask: self.mask,
            samples: judge,
            lookup: self.lookup.clone(),
        };
        Ok(search.finish(&judge).expect("a search run to its end"))
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "these results are exact")]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{TetraRect, vector_from_lonlat};

    const NORTH: [f64; 3] = [0.0, 1.0, 0.0];
    const SOUTH: [f64; 3] = [0.0, -1.0, 0.0];

    /// The northern half of the globe is land.
    fn north() -> LandMask {
        LandMask::from_bools(4, 2, &[true, true, true, true, false, false, false, false]).unwrap()
    }

    fn samples() -> Samples {
        Samples::from_parts(
            vec![NORTH, NORTH, SOUTH],
            vec![NORTH, NORTH, SOUTH],
            vec![1.0, 3.0, 100.0],
            vec![0.5, 0.1, 9.0],
            vec![false, true, true],
        )
        .unwrap()
    }

    #[test]
    fn a_score_is_the_weighted_share_of_what_lands_on_land() {
        let (mask, samples) = (north(), samples());
        let solver = Solver::new(&mask, &samples).unwrap();
        assert_eq!(solver.samples(), &samples);
        let got = solver.score(Orientation::IDENTITY);
        assert_eq!(got.cut, 2.0 / 3.0);
        assert!((got.shape_excess - 0.2).abs() < 1e-15, "{got:?}");
        assert_eq!(got.misscaled, 0.75);
        // Half a turn about x puts the south in the north.
        let turned = solver.score(Orientation::new(0.0, 1.0, 0.0, 0.0).unwrap());
        assert_eq!(turned.cut, 1.0 / 3.0);
        assert_eq!((turned.shape_excess, turned.misscaled), (9.0, 1.0));
    }

    /// Two places by one corner count together, and the worst corner is the
    /// one taken, against the area of a patch: 17.84 of 510.07 of all the
    /// samples stand for, sea and well-sized land too.
    #[test]
    fn the_worst_patch_is_the_corner_with_most_mis_sized_land() {
        // All land but the northernmost row, far from every sample.
        let land: Vec<bool> = (0..40 * 20).map(|i| i >= 40).collect();
        let mask = LandMask::from_bools(40, 20, &land).unwrap();
        let corners = [
            [1.0, 1.0, 1.0],
            [1.0, -1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
        ];
        let places = [0, 0, 1, 2, 3, 2].map(|i: usize| corners[i]);
        let globe = vec![2.0, 3.0, 4.0, 4.5, 1.0, 50.0];
        let samples = |wrong: [bool; 6]| {
            Samples::from_parts(
                vec![NORTH],
                places.to_vec(),
                globe.clone(),
                vec![0.0; 6],
                wrong.to_vec(),
            )
            .unwrap()
        };
        let patch = 17.84 / 510.07 * 64.5;
        for (wrong, want) in [
            ([true, true, true, true, true, false], 5.0),
            ([false, true, true, true, true, false], 4.5),
            ([false, false, true, false, true, false], 4.0),
            ([false, false, false, false, true, false], 1.0),
            ([false; 6], 0.0),
        ] {
            let samples = samples(wrong);
            let got = Solver::new(&mask, &samples)
                .unwrap()
                .score(Orientation::IDENTITY);
            assert!(
                (got.misscaled_patch - want / patch).abs() < 1e-14,
                "{got:?}"
            );
        }
    }

    #[test]
    fn land_that_no_sample_finds_is_not_distorted() {
        let mask = north();
        let samples =
            Samples::from_parts(vec![NORTH], vec![SOUTH], vec![1.0], vec![1.0], vec![true])
                .unwrap();
        let got = Solver::new(&mask, &samples)
            .unwrap()
            .score(Orientation::IDENTITY);
        let want = Score {
            cut: 1.0,
            shape_excess: 0.0,
            misscaled: 0.0,
            misscaled_patch: 0.0,
        };
        assert_eq!(got, want);
    }

    #[test]
    fn a_world_with_nothing_to_choose_is_refused() {
        let samples = samples();
        // One row, so the fraction is that of the pixels.
        let with = |land: usize| {
            let pixels: Vec<bool> = (0..2000).map(|i| i < land).collect();
            let mask = LandMask::from_bools(2000, 1, &pixels).unwrap();
            Solver::new(&mask, &samples).map(|_| ())
        };
        assert_eq!(with(0), Err(SolveError::NoLand(0.0)));
        assert_eq!(with(1), Err(SolveError::NoLand(0.0005)));
        assert_eq!(with(2), Ok(()));
        assert_eq!(with(1998), Ok(()));
        assert_eq!(with(1999), Err(SolveError::NoSea(0.9995)));
        assert_eq!(with(2000), Err(SolveError::NoSea(1.0)));
    }

    #[test]
    fn the_errors_say_which_it_is() {
        let said = SolveError::NoLand(0.000_25).to_string();
        assert!(said.contains("is land (0.025%)"), "{said}");
        let said = SolveError::NoSea(0.999_75).to_string();
        assert!(said.contains("is sea (99.975% is land)"), "{said}");
        assert!(SolveError::Options.to_string().contains("nothing to do"));
    }

    #[test]
    fn a_ceiling_the_cut_is_over_stops_the_scoring() {
        let (mask, samples) = (north(), samples());
        let solver = Solver::new(&mask, &samples).unwrap();
        let q = Orientation::IDENTITY;
        let full = solver.score(q);
        let cut_only = Score {
            cut: full.cut,
            shape_excess: 0.0,
            misscaled: 0.0,
            misscaled_patch: 0.0,
        };
        // The cost of the cut alone: 0.1 (2/3), or 5 (2/3) to fewest cuts, and
        // 20 (2/3 - 0.11).
        for (priority, weight) in [(Priority::Shapes, 0.1), (Priority::Cuts, 5.0)] {
            let least = weight * (2.0 / 3.0) + 20.0 * (2.0 / 3.0 - 0.11);
            let ceilings = [least - 1e-9, least + 1e-12, f64::INFINITY];
            let got = solver.score_batch(&[q, q, q], &ceilings, priority);
            assert_eq!(got, [cut_only, full, full], "{priority:?}");
        }
    }

    #[test]
    #[should_panic(expected = "a ceiling for each")]
    fn every_orientation_of_a_batch_needs_a_ceiling() {
        let (mask, samples) = (north(), samples());
        let solver = Solver::new(&mask, &samples).unwrap();
        let _ = solver.score_batch(&[Orientation::IDENTITY], &[], Priority::Shapes);
    }

    /// A mask of blocks, so that there is land of every longitude and latitude.
    fn blocks(width: usize, height: usize) -> LandMask {
        let land: Vec<bool> = (0..width * height)
            .map(|i| (i % width / 5 + i / width / 3).is_multiple_of(3))
            .collect();
        LandMask::from_bools(width, height, &land).unwrap()
    }

    /// Places all round the globe.
    #[allow(clippy::cast_precision_loss, reason = "small numbers")]
    fn scattered() -> Samples {
        let places: Vec<[f64; 3]> = (0..500)
            .map(|i| {
                let t = f64::from(i);
                vector_from_lonlat(t * 137.507_764, (t / 250.0 - 0.998).asin().to_degrees())
            })
            .collect();
        let n = places.len();
        Samples::from_parts(
            places[..100].to_vec(),
            places,
            (0..n).map(|i| 1.0 + (i % 3) as f64).collect(),
            (0..n).map(|i| (i % 7) as f64 / 7.0).collect(),
            (0..n).map(|i| i % 5 == 0).collect(),
        )
        .unwrap()
    }

    proptest! {
        /// A batch is scored as its orientations are one by one, exactly.
        #[test]
        fn a_batch_scores_as_the_exact_scorer_does(
            q in proptest::collection::vec(proptest::array::uniform4(-1.0..1.0_f64), 1..20),
        ) {
            let q: Vec<Orientation> = q
                .iter()
                .filter_map(|q| Orientation::new(q[0], q[1], q[2], q[3]))
                .collect();
            let (mask, samples) = (blocks(64, 32), scattered());
            let solver = Solver::new(&mask, &samples).unwrap();
            let got = solver.score_batch(&q, &vec![f64::INFINITY; q.len()], Priority::Shapes);
            let want: Vec<Score> = q.iter().map(|&q| solver.score(q)).collect();
            prop_assert_eq!(got, want);
        }

        /// Turning the world about its axis by whole pixels, and the
        /// orientation with it, leaves the score.
        #[test]
        fn turning_world_and_orientation_together_changes_nothing(
            q in proptest::array::uniform4(0.1..1.0_f64),
            columns in 0..64_u32,
        ) {
            let q = Orientation::new(q[0], q[1], q[2], q[3]).unwrap();
            let degrees = f64::from(columns) * 360.0 / 64.0;
            let half = degrees.to_radians() / 2.0;
            let about_north = Orientation::new(half.cos(), 0.0, half.sin(), 0.0).unwrap();
            let (mask, samples) = (blocks(64, 32), scattered());
            let moved = mask.recentred(degrees);
            let want = Solver::new(&mask, &samples).unwrap().score(q);
            let got = Solver::new(&moved, &samples).unwrap().score(q.then(about_north));
            prop_assert!((got.cut - want.cut).abs() < 1e-12, "{got:?} {want:?}");
            prop_assert!((got.shape_excess - want.shape_excess).abs() < 1e-12);
            prop_assert!((got.misscaled - want.misscaled).abs() < 1e-12);
        }
    }

    /// For both frames, an orientation is given up only when each cut alone
    /// costs more than its ceiling, and the cuts it is given up with still do.
    #[test]
    fn a_ceiling_stops_both_frames_only_when_both_are_over_it() {
        let mask = blocks(64, 32);
        let samples = Samples::new(&TetraRect::new());
        let solver = Solver::new(&mask, &samples).unwrap();
        for priority in [Priority::Shapes, Priority::Cuts] {
            let cost = |cut| {
                let alone = Score {
                    cut,
                    shape_excess: 0.0,
                    misscaled: 0.0,
                    misscaled_patch: 0.0,
                };
                search::cost(alone, 0.03, MissizedOf::Land, priority)
            };
            let mut stopped = 0;
            for i in 0..40 {
                let t = f64::from(i);
                let q = Orientation::new(1.0, (t * 0.7).sin(), (t * 1.3).cos(), t / 20.0 - 1.0)
                    .unwrap();
                let ask = |ceiling, frames| solver.batch(&[q], &[ceiling], priority, frames)[0];
                let (full, wide, slide) = ask(f64::INFINITY, FrameChoice::Auto);
                assert!(full.shape_excess > 0.0);
                let alone = ask(f64::INFINITY, FrameChoice::Wide);
                assert_eq!((alone.0.cut, alone.2), (wide, slide));
                assert_eq!(
                    ask(f64::INFINITY, FrameChoice::Classic).0,
                    solver.score_batch(&[q], &[f64::INFINITY], priority)[0]
                );
                // At the cost of the cheaper cut all is scored, but the slides are
                // not tried if the long sides alone put the wide frame over it.
                let least = cost(full.cut.min(wide));
                let (got, across, _) = ask(least, FrameChoice::Auto);
                assert_eq!(got, full);
                assert!(across == wide || (across < wide && cost(across) > least));
                stopped += usize::from(across < wide);
                // Under it, only the cuts, and what is given of the wide one is no
                // more than it is and still over the ceiling, as the classic is.
                let under = least - 1e-9;
                let (given_up, across, _) = ask(under, FrameChoice::Auto);
                assert_eq!((given_up.cut, given_up.shape_excess), (full.cut, 0.0));
                assert!(across <= wide && cost(across) > under, "{across} {wide}");
                assert!(cost(full.cut) > under);
            }
            // Some were stopped on the long sides alone.
            assert!(stopped > 0);
        }
    }

    #[test]
    fn solving_reports_how_far_it_is() {
        let (mask, samples) = (blocks(64, 32), scattered());
        let solver = Solver::new(&mask, &samples).unwrap();
        let options = SearchOptions {
            frame: FrameChoice::Auto,
            trials: 10,
            keep: 2,
            steps: vec![0.1],
            tries: 3,
            batch: 5,
            seed: 1,
            max_missized: 0.03,
            missized_of: MissizedOf::Land,
            priority: Priority::Shapes,
        };
        let mut said = Vec::new();
        // Judged on other samples than those searched.
        let judged = Samples::from_parts(
            samples.border()[..7].to_vec(),
            samples.interior()[..50].to_vec(),
            samples.globe()[..50].to_vec(),
            samples.excess()[..50].to_vec(),
            samples.misscaled()[..50].to_vec(),
        )
        .unwrap();
        let judge = Solver::new(&mask, &judged).unwrap();
        let found = solver
            .solve(options.clone(), &judged, |p| {
                // At once, or a search that never ends hangs or fills the
                // memory.
                assert!(p > said.last().copied().unwrap_or(0.0) && p <= 1.0);
                said.push(p);
            })
            .unwrap();
        assert_eq!(said, [5.0 / 16.0, 10.0 / 16.0, 15.0 / 16.0, 1.0]);
        assert_eq!(found.score, judge.score(found.orientation));
        assert_ne!(found.score, solver.score(found.orientation));
        let bad = SearchOptions {
            trials: 0,
            ..options
        };
        assert_eq!(solver.solve(bad, &judged, |_| {}), Err(SolveError::Options));
    }

    #[test]
    fn an_unfinished_search_has_no_answer() {
        let (mask, samples) = (blocks(64, 32), scattered());
        let solver = Solver::new(&mask, &samples).unwrap();
        let search = Search::new(SearchOptions::default()).unwrap();
        assert_eq!(search.finish(&solver), None);
    }
}
