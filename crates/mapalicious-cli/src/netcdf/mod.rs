//! Reading a gridded variable out of a NetCDF file.
//!
//! What the file says about itself is followed, the user can overrule it, and
//! nothing is guessed: a layout that is not understood is refused and explained.

mod axes;
mod choose;
mod decode;
mod file;
mod report;
mod survey;

pub use axes::{Axis, FoundBy, Spacing, spacing};
pub use choose::Grid;
pub use file::Dataset;
