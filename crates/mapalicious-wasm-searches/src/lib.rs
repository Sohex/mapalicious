//! The browser's way into the searches of the projections besides the
//! tetrahedral rectangle: the sweeps and the Dymaxion's. It is a module of its
//! own, which the page fetches only to run one of them, so that finding the
//! land costs no more to download than it did.
//!
//! It only carries things across: what is worked out, and what is said of it,
//! is the library's.
#![allow(
    clippy::missing_errors_doc,
    reason = "every error is a sentence for the page to show"
)]

use mapalicious::{
    DymaxionOptions, DymaxionSearch, LandMask, Method, Orientation, ProjectionKind, Sweep,
    net_report, sweep_report,
};
use wasm_bindgen::prelude::*;

/// How an orientation turned out.
#[wasm_bindgen(getter_with_clone)]
pub struct Answer {
    /// `w, x, y, z`.
    pub quaternion: Vec<f64>,
    pub cut: f64,
    /// These three are the Dymaxion's alone: what share of its page it fills,
    /// and its net as [`DymaxionNet`](mapalicious::DymaxionNet) has it.
    pub fill: Option<f64>,
    pub tree_parent: Option<Vec<i32>>,
    pub angle: Option<f64>,
    /// What there is to say of it.
    pub verdict: String,
}

impl Answer {
    fn new(orientation: Orientation, cut: f64, verdict: String) -> Self {
        Self {
            quaternion: orientation.quaternion().to_vec(),
            cut,
            fill: None,
            tree_parent: None,
            angle: None,
            verdict,
        }
    }
}

enum State {
    /// A sweep, done in one piece.
    Sweep(Sweep, LandMask),
    Swept(Answer),
    Net(Box<DymaxionSearch>),
}

/// A search for the best orientation. Call [`step`](Self::step) until it says
/// there is nothing left, and then [`finish`](Self::finish). Freeing it cancels
/// it.
#[wasm_bindgen]
pub struct Search {
    state: State,
}

#[wasm_bindgen]
impl Search {
    /// For `projection`, on the land that `bits` holds: see
    /// [`LandMask::bits`]. The seed is the Dymaxion's; a sweep tries
    /// everything.
    #[wasm_bindgen(constructor)]
    pub fn new(
        projection: &str,
        bits: &[u32],
        width: usize,
        height: usize,
        seed: u32,
    ) -> Result<Search, String> {
        let mask = LandMask::from_bits(width, height, bits).map_err(|_| "no mask".to_owned())?;
        let state = match ProjectionKind::from_name(projection).map(ProjectionKind::method) {
            Some(Method::Sweep(sweep)) => State::Sweep(sweep, mask),
            Some(Method::Net) => {
                let options = DymaxionOptions {
                    seed: seed.into(),
                    ..DymaxionOptions::default()
                };
                let search = DymaxionSearch::new(&mask, options).map_err(|e| e.to_string())?;
                State::Net(Box::new(search))
            }
            _ => return Err("there is no such search".to_owned()),
        };
        Ok(Search { state })
    }

    /// Does the next piece. False once there is nothing left.
    pub fn step(&mut self) -> Result<bool, String> {
        match &mut self.state {
            State::Sweep(sweep, mask) => {
                let found = sweep.best(mask).map_err(|e| e.to_string())?;
                let said = sweep_report(&found);
                self.state = State::Swept(Answer::new(found.orientation, found.cut, said));
                Ok(true)
            }
            State::Swept(_) => Ok(false),
            State::Net(search) => Ok(search.step()),
        }
    }

    /// The share of the pieces that are done, from 0 to 1.
    #[must_use]
    pub fn progress(&self) -> f64 {
        match &self.state {
            State::Sweep(..) => 0.0,
            State::Swept(_) => 1.0,
            State::Net(search) => search.progress(),
        }
    }

    pub fn finish(self) -> Result<Answer, String> {
        match self.state {
            State::Sweep(..) => Err("the search is not over".to_owned()),
            State::Swept(answer) => Ok(answer),
            State::Net(search) => {
                let found = search.finish().map_err(|e| e.to_string())?;
                #[allow(clippy::cast_possible_truncation, reason = "a face or -1")]
                let tree = found.net.tree_parent().map(|parent| parent as i32);
                Ok(Answer {
                    fill: Some(found.fill),
                    tree_parent: Some(tree.to_vec()),
                    angle: Some(found.net.angle()),
                    ..Answer::new(found.orientation, found.torn, net_report(&found))
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use mapalicious::solve_dymaxion;

    use super::*;

    /// Two blocks of land, unlike enough that every search has one best.
    fn world() -> LandMask {
        let land: Vec<bool> = (0..90 * 180)
            .map(|i| {
                let (row, col) = (i / 180, i % 180);
                (row > 15 && row < 50 && col > 20 && col < 95)
                    || (row > 45 && row < 75 && col > 120 && col < 150)
            })
            .collect();
        LandMask::from_bools(180, 90, &land).unwrap()
    }

    fn search(projection: &str, mask: &LandMask, seed: u32) -> Result<Search, String> {
        Search::new(projection, &mask.bits(), mask.width(), mask.height(), seed)
    }

    #[test]
    fn a_sweep_is_the_librarys_and_takes_one_step() {
        let mask = world();
        for kind in ProjectionKind::ALL {
            let Method::Sweep(sweep) = kind.method() else {
                continue;
            };
            let want = sweep.best(&mask).unwrap();
            let mut got = search(kind.name(), &mask, 0).unwrap();
            assert_eq!(got.progress().to_bits(), 0.0_f64.to_bits());
            assert_eq!(got.step(), Ok(true));
            assert_eq!(got.progress().to_bits(), 1.0_f64.to_bits());
            assert_eq!(got.step(), Ok(false));
            let got = got.finish().unwrap();
            assert_eq!(got.quaternion, want.orientation.quaternion());
            assert_eq!(got.cut.to_bits(), want.cut.to_bits());
            assert_eq!(got.verdict, sweep_report(&want));
            assert_eq!((got.fill, got.tree_parent, got.angle), (None, None, None));
        }
        let early = search("equal-earth", &mask, 0).unwrap().finish();
        assert_eq!(early.err().unwrap(), "the search is not over");
    }

    #[test]
    fn the_dymaxions_search_is_the_librarys_with_the_seed() {
        let mask = world();
        let options = DymaxionOptions {
            seed: 3,
            ..DymaxionOptions::default()
        };
        let want = solve_dymaxion(&mask, &options).unwrap();
        let mut got = search("dymaxion", &mask, 3).unwrap();
        // Bounded, for a search that never ended to fail and not hang.
        let pieces = (0..1000).take_while(|_| got.step().unwrap()).count();
        // The shortlist and each attitude of it.
        assert_eq!(pieces, 1 + options.keep);
        assert_eq!(got.progress().to_bits(), 1.0_f64.to_bits());
        let got = got.finish().unwrap();
        assert_eq!(got.quaternion, want.orientation.quaternion());
        assert_eq!(got.cut.to_bits(), want.torn.to_bits());
        assert_eq!(got.fill, Some(want.fill));
        assert_eq!(got.angle, Some(want.net.angle()));
        let tree: Vec<i64> = got
            .tree_parent
            .unwrap()
            .into_iter()
            .map(i64::from)
            .collect();
        assert_eq!(tree, want.net.tree_parent());
        assert_eq!(got.verdict, net_report(&want));
    }

    #[test]
    fn what_cannot_be_searched_is_refused() {
        let mask = world();
        for projection in ["tetra-rect", "mercator"] {
            let got = search(projection, &mask, 0).err().unwrap();
            assert_eq!(got, "there is no such search");
        }
        let short = Search::new("dymaxion", &[0], 8, 8, 0).err().unwrap();
        assert_eq!(short, "no mask");
        let sea = LandMask::from_bools(8, 4, &[false; 32]).unwrap();
        let nothing = "there is nothing to solve for";
        assert!(
            search("dymaxion", &sea, 0)
                .err()
                .unwrap()
                .starts_with(nothing)
        );
        let mut swept = search("lambert", &sea, 0).unwrap();
        assert!(swept.step().unwrap_err().starts_with(nothing));
    }
}
