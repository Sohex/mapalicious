//! The browser's entry point to mapalicious: finding the land in a picture,
//! mending what was found, and the solver's search, whose scores a shader
//! supplies. The page runs it in a worker.
//!
//! It only carries things across: what is worked out is worked out by the
//! library.
#![allow(
    clippy::missing_errors_doc,
    reason = "every error is a sentence for the page to show"
)]

use mapalicious::{
    CONFIDENT, DetectOptions, Detection, Frame, FrameChoice, Ice, Image, LandMask, MissizedScope,
    Orientation, Priority, Samples, Score, Search, SearchOptions, Solver, TetraRect,
    confidence_report, detect_land, land_warning, on_white, verdict,
};
use wasm_bindgen::prelude::*;

/// How many mends can be taken back.
const HISTORY: usize = 10;

/// What ice may be taken for, as the page numbers it.
const ICE: [Ice; 3] = [Ice::Auto, Ice::Land, Ice::Sea];

#[derive(Clone)]
enum Source {
    Detected(Box<Detection>),
    /// A mask that was given, and what gave it.
    Given(LandMask, &'static str),
}

/// What is land, and how that is known.
#[wasm_bindgen]
pub struct Land {
    now: Source,
    before: Vec<Source>,
}

/// The pixels of a picture of this size, four bytes each.
fn check(rgba: &[u8], width: usize, height: usize) -> Result<(), String> {
    let bytes = width.checked_mul(height).and_then(|n| n.checked_mul(4));
    if width == 0 || height == 0 || bytes != Some(rgba.len()) {
        return Err(format!(
            "{} bytes do not make a {width} x {height} picture",
            rgba.len()
        ));
    }
    Ok(())
}

#[wasm_bindgen]
impl Land {
    /// The land of a picture, as red, green, blue and alpha: what its
    /// transparency says, if it says anything, and otherwise what the look of it
    /// says.
    pub fn detect(rgba: &[u8], width: usize, height: usize) -> Result<Land, String> {
        check(rgba, width, height)?;
        let pixels = rgba.as_chunks::<4>().0;
        let alpha: Vec<u8> = pixels.iter().map(|p| p[3]).collect();
        let clear = LandMask::from_alpha(width, height, &alpha).map_err(|e| e.to_string())?;
        let now = if let Some(mask) = clear {
            Source::Given(mask, "its transparency: solid is land, clear is sea")
        } else {
            let rgb: Vec<u8> = pixels
                .iter()
                .flat_map(|&[r, g, b, a]| [r, g, b].map(|c| on_white(c, a)))
                .collect();
            // Not the error's own words, whose numbers would add to the download.
            let image = Image::new(width, height, &rgb).map_err(|_| "no picture".to_owned())?;
            Source::Detected(Box::new(detect_land(&image, &DetectOptions::default())))
        };
        Ok(Land {
            now,
            before: Vec::new(),
        })
    }

    fn mask(&self) -> &LandMask {
        match &self.now {
            Source::Detected(found) => &found.mask,
            Source::Given(mask, _) => mask,
        }
    }

    fn keep(&mut self) {
        if self.before.len() == HISTORY {
            self.before.remove(0);
        }
        self.before.push(self.now.clone());
    }

    /// Takes a mask drawn in a picture in place of what there is.
    pub fn upload(&mut self, rgba: &[u8], width: usize, height: usize) -> Result<(), String> {
        check(rgba, width, height)?;
        let mask = LandMask::from_rgba_picture(width, height, rgba)
            .map_err(|e| format!("not a mask: {e}; a mask is black and white, with land white"))?;
        self.keep();
        self.now = Source::Given(mask, "the mask you gave: white is land");
        Ok(())
    }

    /// Turns a whole colour group from land to sea, or back.
    pub fn flip_group(&mut self, group: usize) -> Result<(), String> {
        let Source::Detected(found) = &self.now else {
            return Err("there are no colour groups".to_owned());
        };
        if group >= found.groups.len() {
            return Err("there is no such group".to_owned());
        }
        self.keep();
        if let Source::Detected(found) = &mut self.now {
            found.flip(group);
        }
        Ok(())
    }

    /// Turns the one stretch of land or sea where the vector points into the
    /// other.
    pub fn flip_region(&mut self, x: f64, y: f64, z: f64) {
        let (lon, lat) = mapalicious::lonlat_from_vector([x, y, z]);
        let (row, col) = self.mask().pixel(lon, lat);
        self.keep();
        match &mut self.now {
            Source::Detected(found) => found.flip_region(row, col),
            Source::Given(mask, _) => mask.flip_region(row, col),
        }
    }

    /// Takes the ice for what was found (0), land (1) or sea (2).
    pub fn set_ice(&mut self, ice: usize) -> Result<(), String> {
        let (Source::Detected(_), Some(&ice)) = (&self.now, ICE.get(ice)) else {
            return Err("there is no such choice".to_owned());
        };
        self.keep();
        if let Source::Detected(found) = &mut self.now {
            found.set_ice(ice);
        }
        Ok(())
    }

    /// What the ice is taken for, as [`set_ice`](Self::set_ice) numbers it;
    /// nothing if there is no ice to choose about.
    #[must_use]
    pub fn ice(&self) -> Option<usize> {
        match &self.now {
            Source::Detected(found) if found.has_ice() => {
                ICE.iter().position(|&ice| ice == found.ice())
            }
            _ => None,
        }
    }

    /// Turns all land to sea and all sea to land.
    pub fn invert(&mut self) {
        self.keep();
        match &mut self.now {
            Source::Detected(found) => found.invert(),
            Source::Given(mask, _) => mask.invert(),
        }
    }

    /// Takes back the last mend, if there is one.
    pub fn undo(&mut self) {
        if let Some(before) = self.before.pop() {
            self.now = before;
        }
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.before.is_empty()
    }

    #[must_use]
    pub fn width(&self) -> usize {
        self.mask().width()
    }

    #[must_use]
    pub fn height(&self) -> usize {
        self.mask().height()
    }

    /// A grey level for each pixel: see [`LandMask::grey`].
    #[must_use]
    pub fn grey(&self) -> Vec<u8> {
        self.mask().grey()
    }

    /// A bit for each pixel: see [`LandMask::bits`].
    #[must_use]
    pub fn bits(&self) -> Vec<u32> {
        self.mask().bits()
    }

    /// The share of the globe's area that is land.
    #[must_use]
    pub fn land_fraction(&self) -> f64 {
        self.mask().land_fraction()
    }

    /// Where the land is from.
    #[must_use]
    pub fn source(&self) -> String {
        match &self.now {
            Source::Detected(_) => "the look of the picture".to_owned(),
            Source::Given(_, from) => (*from).to_owned(),
        }
    }

    /// False if the look of the picture left too much doubt to solve on without
    /// a person's say.
    #[must_use]
    pub fn confident(&self) -> bool {
        match &self.now {
            Source::Detected(found) => found.confidence >= CONFIDENT,
            Source::Given(..) => true,
        }
    }

    /// What there is to say of the land, a line each.
    #[must_use]
    pub fn report(&self) -> String {
        let said = match &self.now {
            Source::Detected(found) => {
                confidence_report(found.confidence, found.unsure, found.doubt)
            }
            Source::Given(mask, _) => land_warning(mask.land_fraction())
                .map(str::to_owned)
                .into_iter()
                .collect(),
        };
        said.join("\n")
    }

    /// For each colour group its red, green and blue, the share of the globe it
    /// covers, and 1 if it is land.
    #[must_use]
    pub fn groups(&self) -> Vec<f64> {
        let Source::Detected(found) = &self.now else {
            return Vec::new();
        };
        found
            .groups
            .iter()
            .flat_map(|g| {
                let [r, green, b] = g.colour.map(f64::from);
                [r, green, b, g.area, f64::from(u8::from(g.land))]
            })
            .collect()
    }
}

/// How an orientation turned out.
#[wasm_bindgen(getter_with_clone)]
pub struct Answer {
    /// `w, x, y, z`.
    pub quaternion: Vec<f64>,
    pub cut: f64,
    pub shape_excess: f64,
    pub misscaled: f64,
    /// The wide frame's slide, or nothing for the classic frame.
    pub slide: Option<f64>,
    pub misscaled_local: f64,
    /// The limit that was searched for, what it is a share of and what came
    /// first, as an orientation file records them.
    pub max_missized: f64,
    pub missized_scope: String,
    pub priority: String,
    /// What there is to say of it, a line each.
    pub verdict: String,
}

/// A search for the best orientation. Ask for a batch, have it scored, supply
/// the scores, until there is no batch left, and then finish. Freeing it
/// cancels it.
#[wasm_bindgen]
pub struct Solve {
    search: Search,
    mask: LandMask,
    samples: Samples,
    judge: Option<Samples>,
    classic_alone: bool,
    missized_scope: MissizedScope,
}

/// The frames that may be solved for, as the page numbers them.
const FRAMES: [FrameChoice; 3] = [FrameChoice::Auto, FrameChoice::Classic, FrameChoice::Wide];

/// The frames as bits: 1 for the classic one and 2 for the wide.
fn bits(frames: FrameChoice) -> u32 {
    match frames {
        FrameChoice::Auto => 3,
        FrameChoice::Classic => 1,
        FrameChoice::Wide => 2,
    }
}

/// Orientations from `w, x, y, z` in turn.
fn orientations(quaternions: &[f32]) -> Result<Vec<Orientation>, String> {
    quaternions
        .as_chunks::<4>()
        .0
        .iter()
        .map(|q| {
            let [w, x, y, z] = q.map(f64::from);
            Orientation::new(w, x, y, z).ok_or_else(|| "not a rotation".to_owned())
        })
        .collect()
}

#[wasm_bindgen]
impl Solve {
    /// `batch` is the most orientations to ask for at once, and `frame` the
    /// frames to search: either (0), the classic one (1) or the wide one (2).
    /// `max_missized` is the most that may be missized, a share of what
    /// `missized_scope` numbers in [`MissizedScope::ALL`], and `priority` numbers
    /// what comes first in [`Priority::ALL`]: see [`SearchOptions`].
    #[wasm_bindgen(constructor)]
    pub fn new(
        land: &Land,
        seed: u32,
        batch: usize,
        frame: usize,
        max_missized: f64,
        missized_scope: usize,
        priority: usize,
    ) -> Result<Solve, String> {
        let frame = *FRAMES.get(frame).ok_or("there is no such frame")?;
        let missized_scope = *MissizedScope::ALL
            .get(missized_scope)
            .ok_or("there is no such share")?;
        let priority = *Priority::ALL
            .get(priority)
            .ok_or("there is no such priority")?;
        let mask = land.mask().clone();
        let samples = Samples::new(&TetraRect::new());
        // Refuses a world with nothing to choose.
        Solver::new(&mask, &samples).map_err(|e| e.to_string())?;
        let options = SearchOptions {
            frame,
            seed: seed.into(),
            batch,
            max_missized,
            missized_scope,
            priority,
            ..SearchOptions::default()
        };
        Ok(Solve {
            search: Search::new(options).map_err(|e| e.to_string())?,
            mask,
            samples,
            judge: None,
            classic_alone: frame == FrameChoice::Classic,
            missized_scope,
        })
    }

    /// The samples to score on: see [`Samples::packed`].
    #[must_use]
    pub fn border(&self) -> Vec<f32> {
        self.samples.packed().border
    }

    #[must_use]
    pub fn interior(&self) -> Vec<f32> {
        self.samples.packed().interior
    }

    #[must_use]
    pub fn marks(&self) -> Vec<f32> {
        self.samples.packed().marks
    }

    #[must_use]
    pub fn sides(&self) -> Vec<f32> {
        self.samples.packed().sides
    }

    #[must_use]
    pub fn banks(&self) -> Vec<f32> {
        self.samples.packed().banks
    }

    #[must_use]
    pub fn each(&self) -> usize {
        self.samples.packed().each
    }

    #[must_use]
    pub fn long_share(&self) -> f32 {
        self.samples.packed().long_share
    }

    /// [`PackedSamples::per_zone`](mapalicious::PackedSamples), for the scorer
    /// to give the worst area's share, if the limit is on that; zeros if it
    /// is on all the land's.
    #[must_use]
    pub fn per_zone(&self) -> Vec<f32> {
        match self.missized_scope {
            MissizedScope::Global => vec![0.0; 4],
            MissizedScope::Local => self.samples.packed().per_zone.to_vec(),
        }
    }

    /// The frames the batch that is out is to be scored for: 1 for the classic
    /// one, 2 for the wide one, or both, 3.
    #[must_use]
    pub fn wants(&self) -> u32 {
        bits(self.search.wants())
    }

    /// The orientations to score next, `w, x, y, z` each.
    #[allow(clippy::cast_possible_truncation, reason = "to the shader's precision")]
    pub fn next_batch(&mut self) -> Option<Vec<f32>> {
        let batch = self.search.next_batch()?;
        Some(
            batch
                .iter()
                .flat_map(|q| q.quaternion().map(|c| c as f32))
                .collect(),
        )
    }

    /// The scores of the batch that is out: cut, shape excess, the missized
    /// share that the limit is on and the wide frame's cut, for each. A cut
    /// that was not
    /// [`wanted`](Self::wants) is not read.
    pub fn supply(&mut self, scores: &[f32]) -> Result<(), String> {
        let wants = self.search.wants();
        let (mut all, mut wide) = (Vec::new(), Vec::new());
        for s in scores.as_chunks::<4>().0 {
            let cut = if wants == FrameChoice::Wide {
                s[3]
            } else {
                s[0]
            };
            // The shader gives the one share that the limit is on. The search
            // never reads the other, which is not known.
            let (misscaled, misscaled_local) = match self.missized_scope {
                MissizedScope::Global => (s[2].into(), f64::NAN),
                MissizedScope::Local => (f64::NAN, s[2].into()),
            };
            all.push(Score {
                cut: cut.into(),
                shape_excess: s[1].into(),
                misscaled,
                misscaled_local,
            });
            wide.push(s[3].into());
        }
        if self.search.next_batch().map(<[_]>::len) != Some(all.len()) {
            return Err("a score is wanted for each orientation of the batch".to_owned());
        }
        if wants == FrameChoice::Auto {
            self.search.supply_both(&all, &wide);
        } else {
            self.search.supply(&all);
        }
        Ok(())
    }

    #[must_use]
    pub fn progress(&self) -> f64 {
        self.search.progress()
    }

    /// Works out what [`finish`](Self::finish) judges by, which may be done
    /// while a batch is being scored.
    pub fn prepare(&mut self) {
        if self.judge.is_none() {
            self.judge = Some(self.dense());
        }
    }

    /// The samples to judge by, with the wide frame's border if it is searched
    /// for: that takes longer to make than all the rest.
    fn dense(&self) -> Samples {
        let map = TetraRect::new();
        if self.classic_alone {
            Samples::dense_classic(&map)
        } else {
            Samples::dense(&map)
        }
    }

    /// Scores what the search arrived at exactly, and chooses.
    pub fn finish(mut self) -> Result<Answer, String> {
        let judge = self.judge.take().unwrap_or_else(|| self.dense());
        let solver = Solver::new(&self.mask, &judge).map_err(|e| e.to_string())?;
        let found = self
            .search
            .finish(&solver)
            .ok_or_else(|| "the search is not over".to_owned())?;
        Ok(Answer {
            quaternion: found.orientation.quaternion().to_vec(),
            cut: found.score.cut,
            shape_excess: found.score.shape_excess,
            misscaled: found.score.misscaled,
            misscaled_local: found.score.misscaled_local,
            slide: match found.frame {
                Frame::Classic => None,
                Frame::Wide(slide) => Some(slide.get()),
            },
            max_missized: found.max_missized,
            missized_scope: found.missized_scope.name().to_owned(),
            priority: found.priority.name().to_owned(),
            verdict: verdict(&found).join("\n"),
        })
    }

    /// Scores orientations on the CPU on the samples the shader is given, five
    /// numbers to each: cut, shape excess, the missized share of the land,
    /// the wide frame's cut and the missized share of the worst area. For
    /// testing the shader.
    pub fn score_exactly(&self, quaternions: &[f32]) -> Result<Vec<f64>, String> {
        let solver = Solver::new(&self.mask, &self.samples).map_err(|e| e.to_string())?;
        Ok(orientations(quaternions)?
            .into_iter()
            .flat_map(|q| {
                let s = solver.score(q);
                // The samples have a wide border.
                let wide = solver.score_wide(q).map_or(0.0, |(wide, _)| wide.cut);
                [s.cut, s.shape_excess, s.misscaled, wide, s.misscaled_local]
            })
            .collect())
    }
}
