//! Telling a NetCDF file by its first bytes, which needs no NetCDF support.

/// What an HDF5 file, and so a NetCDF-4 one, starts with.
pub(crate) const HDF5: &[u8] = b"\x89HDF\r\n\x1a\n";

/// What is said of a NetCDF file when there is no support for reading it.
#[cfg(not(feature = "netcdf"))]
pub(crate) const WITHOUT: &str = "this is a NetCDF file, and this mapalicious was built without \
                                  NetCDF support";

/// Whether these are the first bytes of a classic NetCDF or HDF5 file.
pub(crate) fn is_netcdf(head: &[u8]) -> bool {
    matches!(head, [b'C', b'D', b'F', 1 | 2 | 5, ..]) || head.starts_with(HDF5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_classic_versions_and_hdf5_are_known() {
        for head in [&b"CDF\x01"[..], b"CDF\x02", b"CDF\x05rest", HDF5] {
            assert!(is_netcdf(head), "{head:?}");
        }
        for head in [
            &b"CDF\x03"[..],
            b"XDF\x01",
            b"CDF",
            b"\x89PNG\r\n\x1a\n",
            b"",
        ] {
            assert!(!is_netcdf(head), "{head:?}");
        }
    }
}
