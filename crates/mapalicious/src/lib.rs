//! Draws a world map oriented to keep land off its cuts.
//!
//! The library does no file I/O and knows no file formats.

mod sphere;

pub use sphere::{lonlat_from_vector, vector_from_lonlat};
