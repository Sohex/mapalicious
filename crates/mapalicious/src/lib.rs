//! Draws a world map oriented to keep land off its cuts.
//!
//! The library does no file I/O and knows no file formats.

mod image;
mod mask;
mod measure;
mod orientation;
mod projection;
mod projections;
mod render;
mod report;
mod solve;
mod sphere;
mod sweep;
mod tetra;
#[cfg(test)]
mod web;

pub use image::{Image, on_white};
pub use mask::{
    CONFIDENT, ColourGroup, DetectOptions, Detection, Doubt, Ice, LandMask, MaskError, NotAMask,
    NotBlackAndWhite, detect_land, grey_levels,
};
pub use measure::{Detail, Measures, Survey};
pub use orientation::Orientation;
pub use projection::{Cuts, Extent, Projection, Seam};
pub use projections::{
    DymaxionNet, EqualEarth, Lambert, MOST_FACES, Method, NetError, NetFace, PolyhedralNet,
    ProjectionKind, WinkelTripel,
};
pub use render::{
    BACKGROUND, Map, RenderError, RenderOptions, map_size, render, render_overwriting,
};
pub use report::{
    COAST_TINT, LAND_TINT, SEA_TINT, confidence_report, land_warning, net_report, sweep_report,
    verdict,
};
pub use solve::{
    BadSamples, DymaxionOptions, DymaxionSearch, DymaxionSolution, FrameChoice, MissizedScope,
    PackedSamples, Priority, SCALES, Samples, Score, Search, SearchOptions, Solution, SolveError,
    Solver, Tier, solve_dymaxion,
};
pub use sphere::{lonlat_from_vector, vector_from_lonlat};
pub use sweep::{Sweep, Swept};
pub use tetra::{Frame, Slide, TetraRect};
