//! Telling land from sea by the look of a picture, and saying how sure that is.
//!
//! The picture is shrunk, each pixel is called sea, land or unsure by its
//! colour, drawn lines are taken out, unsure areas are settled by what they
//! border, and small water is given to the land.

mod colour;
mod confidence;
pub(super) mod grid;
mod shrink;
mod steps;

use super::LandMask;
use crate::Image;

pub use confidence::Doubt;
use confidence::Settled;

/// The widest a picture is worked on.
const WORK_WIDTH: usize = 2048;

/// The confidence at and above which a mask is good enough to use unasked.
pub const CONFIDENT: f64 = 0.6;

/// What detection is told.
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct DetectOptions {
    /// What to take ice for.
    pub ice: Ice,
}

/// What ice is taken for: the pale areas that run far along the sea, as ice
/// and snow are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ice {
    /// Land where it ends sharply at the water, and sea where it fades into it.
    #[default]
    Auto,
    /// All of it is land.
    Land,
    /// All of it is sea.
    Sea,
}

/// Pixels of like colour, which a user may know to be all land or all sea.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColourGroup {
    /// Their mean colour.
    pub colour: [u8; 3],
    /// The share of the globe's area they cover.
    pub area: f64,
    /// Whether most of them are land in the mask.
    pub land: bool,
}

/// What [`detect_land`] found.
#[derive(Clone, Debug)]
pub struct Detection {
    /// Land and sea, no more than 2048 pixels wide.
    pub mask: LandMask,
    /// How far to trust the mask, from 0 to 1: at [`CONFIDENT`] or above, about
    /// 95% of the globe's area or more has been right on test pictures. Blue
    /// land beside a sea of another colour is the exception: it is taken the
    /// wrong way round, and with confidence. This is not a probability, nor a
    /// share of the mask that is right.
    pub confidence: f64,
    /// What weighs most against the mask, if anything does.
    pub doubt: Option<Doubt>,
    /// The share of the globe whose colour did not say, and which was settled
    /// by what lies round it.
    pub unsure: f64,
    /// The mask's pixels sorted by colour.
    pub groups: Vec<ColourGroup>,
    /// The group of each pixel of the mask.
    pub(in crate::mask) group_of: Vec<u8>,
    /// The pixels that are ice.
    ice: LandMask,
    /// What the ice is taken for, and the mask as it was found.
    taken: Ice,
    found: LandMask,
}

impl Detection {
    /// Whether there is any ice to take for land or sea.
    #[must_use]
    pub fn has_ice(&self) -> bool {
        self.ice.land_fraction() > 0.0
    }

    /// What the ice is taken for.
    #[must_use]
    pub fn ice(&self) -> Ice {
        self.taken
    }

    /// Takes the ice for land, for sea, or for what it was found to be. Only
    /// ice changes: whatever else was mended stays. The confidence is of what
    /// was found, and does not change either.
    pub fn set_ice(&mut self, ice: Ice) {
        self.taken = ice;
        let old = &self.mask;
        self.mask = LandMask::build(old.width(), old.height(), |row, col| {
            if !self.ice.get(row, col) {
                return old.get(row, col);
            }
            match ice {
                Ice::Auto => self.found.get(row, col),
                Ice::Land => true,
                Ice::Sea => false,
            }
        });
        self.recount();
    }

    /// What all turned from land to sea does to the ice: what was chosen as
    /// land is now sea, and what was found is turned too.
    pub(super) fn invert_ice(&mut self) {
        self.found.invert();
        self.taken = match self.taken {
            Ice::Auto => Ice::Auto,
            Ice::Land => Ice::Sea,
            Ice::Sea => Ice::Land,
        };
    }

    /// Turns a whole colour group from land to sea, or back.
    ///
    /// # Panics
    ///
    /// If there is no such group.
    pub fn flip(&mut self, group: usize) {
        let land = !self.groups[group].land;
        self.groups[group].land = land;
        let width = self.mask.width();
        let old = &self.mask;
        self.mask = LandMask::build(width, old.height(), |row, col| {
            if usize::from(self.group_of[row * width + col]) == group {
                land
            } else {
                old.get(row, col)
            }
        });
    }
}

/// Tells land from sea in a picture of the whole globe.
///
/// The answer is the same however many threads there are, and a picture turned
/// by whole columns of the working size gives the same mask turned.
#[must_use]
pub fn detect_land(image: &Image, options: &DetectOptions) -> Detection {
    let (source_width, source_height) = image.size();
    let picture = shrink::shrink(image, WORK_WIDTH);
    let grid = picture.grid();
    let mut colours = colour::Colours::new(&grid, &picture.rgb);
    colours.teal_sea = colours.teal_sea && steps::teal_is_water(&grid, &colours);
    let flat = colours.flat_sea();
    let classes = colours.classes(flat.as_ref());

    let reach = steps::line_reach(grid.width, flat.is_some());
    let mut labels = grid.without_lines(&classes, reach);
    let unsure = grid.share(|i| labels[i] == steps::UNSURE);
    let pale: Vec<bool> = labels
        .iter()
        .zip(&colours.of)
        .map(|(&label, &cell)| {
            label == steps::UNSURE && colours.cells[usize::from(cell)].lab.is_pale()
        })
        .collect();
    let close = steps::settle(&grid, &mut labels, &colours);
    steps::clear_boxes(&grid, &mut labels);
    steps::clear_specks(&grid, &mut labels);
    steps::fill_lakes(&grid, &mut labels);

    let evidence = confidence::Evidence::gather(
        (source_width, source_height),
        &grid,
        &colours,
        &classes,
        &labels,
        Settled { unsure, close },
    );
    let (confidence, doubt) = evidence.weigh();

    let mask = LandMask::build(grid.width, grid.height, |row, col| {
        labels[row * grid.width + col] == steps::LAND
    });
    let ice = steps::ice(&grid, &pale, &labels);
    let ice = LandMask::build(grid.width, grid.height, |row, col| {
        ice[row * grid.width + col]
    });
    let (groups, group_of) = colours.groups(&grid, &labels);
    let mut detection = Detection {
        found: mask.clone(),
        mask,
        confidence,
        doubt,
        unsure,
        groups,
        group_of,
        ice,
        taken: Ice::Auto,
    };
    if options.ice != Ice::Auto {
        detection.set_ice(options.ice);
    }
    detection
}
