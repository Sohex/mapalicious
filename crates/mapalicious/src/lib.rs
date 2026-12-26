//! Draws a world map oriented to keep land off its cuts.
//!
//! The library does no file I/O and knows no file formats.

mod orientation;
mod projection;
mod sphere;
mod tetra;

pub use orientation::Orientation;
pub use projection::{Extent, Projection};
pub use sphere::{lonlat_from_vector, vector_from_lonlat};
pub use tetra::TetraRect;
