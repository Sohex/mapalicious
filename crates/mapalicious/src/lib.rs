//! Draws a world map oriented to keep land off its cuts.
//!
//! The library does no file I/O and knows no file formats.

mod image;
mod mask;
mod orientation;
mod projection;
mod render;
mod solve;
mod sphere;
mod tetra;
#[cfg(test)]
mod web;

pub use image::Image;
pub use mask::{
    CONFIDENT, ColourGroup, DetectOptions, Detection, Doubt, LandMask, MaskError, NotBlackAndWhite,
    detect_land,
};
pub use orientation::Orientation;
pub use projection::{Extent, Projection};
pub use render::{
    BACKGROUND, Map, RenderError, RenderOptions, map_size, render, render_overwriting,
};
pub use solve::{
    BadSamples, Samples, Score, Search, SearchOptions, Solution, SolveError, Solver, Tier,
};
pub use sphere::{lonlat_from_vector, vector_from_lonlat};
pub use tetra::TetraRect;
