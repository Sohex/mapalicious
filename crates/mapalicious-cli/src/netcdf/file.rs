//! Opening a file, having checked that all of it is there.
//!
//! The reader underneath takes a header's word for how long the file is, so a
//! file cut short would be read in part, or not found out until later.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use netcdf_reader::{NcFile, NcFormat, NcSliceInfo, NcSliceInfoElem, NcVariable};

use crate::Failure;
use crate::kind::HDF5;

// A header may claim any size, so what is read is bounded here.
/// The most cells taken from one variable: as many as the pixels of a picture.
pub(super) const MAX_CELLS: u64 = 1 << 28;
/// The longest axis read.
const MAX_AXIS: u64 = 1 << 20;

/// Whether a grid of this many rows and columns is more than is read.
pub(super) fn too_many_cells(rows: u64, columns: u64) -> bool {
    rows.checked_mul(columns).is_none_or(|n| n > MAX_CELLS)
}

pub(super) fn too_long(axis: u64) -> bool {
    axis > MAX_AXIS
}
/// Enough of a file to hold an HDF5 superblock's end-of-file address.
const HEAD: u64 = 64;

/// An opened NetCDF file.
pub struct Dataset {
    pub(super) file: NcFile,
}

impl Dataset {
    /// Opens a classic or NetCDF-4 file.
    ///
    /// # Errors
    ///
    /// [`Failure::Failed`] if it cannot be read, is damaged or is cut short.
    pub fn open(path: &Path) -> Result<Self, Failure> {
        let cannot = |e: std::io::Error| Failure::Failed(format!("cannot read the file: {e}"));
        let file = File::open(path).map_err(cannot)?;
        let length = file.metadata().map_err(cannot)?.len();
        let mut head = Vec::new();
        file.take(HEAD).read_to_end(&mut head).map_err(cannot)?;
        check_end(&head, length)?;
        let file = NcFile::open(path).map_err(damaged)?;
        Self::checked(file, length)
    }

    /// Opens a file held in memory.
    ///
    /// # Errors
    ///
    /// As [`Dataset::open`].
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, Failure> {
        let length = bytes.len() as u64;
        check_end(&bytes, length)?;
        let file = NcFile::from_vec(bytes).map_err(damaged)?;
        Self::checked(file, length)
    }

    /// Classic data lie where the header says, so their ends can be checked
    /// against the file's. The record variables' are checked on opening.
    fn checked(file: NcFile, length: u64) -> Result<Self, Failure> {
        if !matches!(file.format(), NcFormat::Nc4 | NcFormat::Nc4Classic) {
            for var in file.variables().map_err(damaged)? {
                if var.dimensions.first().is_some_and(|d| d.is_unlimited) {
                    continue;
                }
                let size = var.dtype.size().map_err(damaged)? as u64;
                let end = var
                    .num_elements()
                    .ok()
                    .and_then(|n| n.checked_mul(size))
                    .and_then(|bytes| bytes.checked_add(var.data_offset));
                if end.is_none_or(|end| end > length) {
                    return Err(damaged(format!(
                        "it is cut short: {} is said to reach past the end",
                        var.name
                    )));
                }
            }
        }
        Ok(Self { file })
    }

    pub(super) fn variables(&self) -> Result<&[NcVariable], Failure> {
        self.file.variables().map_err(damaged)
    }

    /// The classic format or the NetCDF-4 one the file is in.
    pub(super) fn format(&self) -> &'static str {
        match self.file.format() {
            NcFormat::Classic => "NetCDF classic (CDF-1)",
            NcFormat::Offset64 => "NetCDF 64-bit offset (CDF-2)",
            NcFormat::Cdf5 => "NetCDF 64-bit data (CDF-5)",
            NcFormat::Nc4 => "NetCDF-4",
            NcFormat::Nc4Classic => "NetCDF-4, classic model",
        }
    }

    pub(super) fn has_groups(&self) -> bool {
        self.file
            .root_group()
            .is_ok_and(|root| !root.groups.is_empty())
    }

    /// The stored numbers of part of a variable, `ranges` giving for each of its
    /// dimensions one index, or `None` for all of it.
    pub(super) fn stored(&self, name: &str, ranges: &[Option<u64>]) -> Result<Vec<f64>, Failure> {
        let selections = ranges
            .iter()
            .map(|range| match *range {
                Some(index) => NcSliceInfoElem::Index(index),
                None => NcSliceInfoElem::Slice {
                    start: 0,
                    end: u64::MAX,
                    step: 1,
                },
            })
            .collect();
        let part = self
            .file
            .read_variable_slice_as_f64(name, &NcSliceInfo { selections })
            .map_err(damaged)?;
        // In the order of the dimensions, the last running fastest.
        Ok(if part.is_standard_layout() {
            part.into_raw_vec_and_offset().0
        } else {
            part.iter().copied().collect()
        })
    }
}

/// An HDF5 file records where it ends, which the reader does not compare with
/// the file.
fn check_end(head: &[u8], length: u64) -> Result<(), Failure> {
    if !head.starts_with(HDF5) {
        return Ok(());
    }
    match hdf5_end(head) {
        Some(end) if end <= length => Ok(()),
        _ => Err(damaged("it is cut short")),
    }
}

/// The end-of-file address of the superblock at the start of `head`.
fn hdf5_end(head: &[u8]) -> Option<u64> {
    // The size of an address, and where the superblock's addresses begin.
    let (size, addresses) = match *head.get(8)? {
        0 => (*head.get(13)?, 24),
        1 => (*head.get(13)?, 28),
        2 | 3 => (*head.get(9)?, 12),
        _ => return None,
    };
    let size = usize::from(size);
    if !matches!(size, 2 | 4 | 8) {
        return None;
    }
    // The end of file is the third of them.
    let at = addresses + 2 * size;
    let mut word = [0; 8];
    word[..size].copy_from_slice(head.get(at..at + size)?);
    Some(u64::from_le_bytes(word))
}

pub(super) fn damaged(why: impl std::fmt::Display) -> Failure {
    Failure::Failed(format!("damaged or not a NetCDF file: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A superblock of `version` whose end-of-file address is `end`.
    fn superblock(version: u8, size: u8, end: u64) -> Vec<u8> {
        let mut head = HDF5.to_vec();
        head.resize(64, 0);
        head[8] = version;
        let (at_size, addresses) = match version {
            0 => (13, 24),
            1 => (13, 28),
            _ => (9, 12),
        };
        head[at_size] = size;
        let size = usize::from(size);
        let at = addresses + 2 * size;
        head[at..at + size].copy_from_slice(&end.to_le_bytes()[..size]);
        head
    }

    #[test]
    fn the_end_is_found_in_every_version() {
        for version in [0, 1, 2, 3] {
            for size in [2, 4, 8] {
                let head = superblock(version, size, 0x0201);
                assert_eq!(hdf5_end(&head), Some(0x0201), "{version} {size}");
                assert!(check_end(&head, 0x0201).is_ok());
                assert!(check_end(&head, 0x0200).is_err());
            }
        }
    }

    #[test]
    fn what_is_read_is_bounded() {
        assert!(!too_many_cells(1 << 14, 1 << 14));
        assert!(too_many_cells(1 << 14, (1 << 14) + 1));
        assert!(too_many_cells(1 << 40, 1 << 40));
        assert!(!too_long(1 << 20));
        assert!(too_long((1 << 20) + 1));
    }

    #[test]
    fn a_superblock_that_cannot_be_read_is_refused() {
        for head in [
            superblock(4, 8, 1),
            superblock(2, 3, 1),
            HDF5.to_vec(),
            superblock(0, 8, 1)[..30].to_vec(),
        ] {
            assert!(check_end(&head, 1 << 40).is_err(), "{head:?}");
        }
        assert!(check_end(b"CDF\x01", 4).is_ok());
    }
}
