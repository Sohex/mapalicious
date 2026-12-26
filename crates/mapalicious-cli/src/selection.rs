//! Which part of a NetCDF file to take.

/// What the user says about a NetCDF file, where the file leaves a choice or is
/// to be overruled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// The variable to take.
    pub var: Option<String>,
    /// An index, counting from 0, along each named extra dimension.
    pub at: Vec<(String, u64)>,
    /// The variable holding the latitudes.
    pub lat_var: Option<String>,
    /// The variable holding the longitudes.
    pub lon_var: Option<String>,
}

/// Reads `DIM=INDEX`.
pub(crate) fn at(text: &str) -> Result<(String, u64), String> {
    let wanted = || "expected DIM=INDEX, such as time=0, counting from 0".to_owned();
    // A dimension's name may hold an equals sign, an index may not.
    let (name, index) = text.rsplit_once('=').ok_or_else(wanted)?;
    if name.is_empty() {
        return Err(wanted());
    }
    let index = index.parse().map_err(|_| wanted())?;
    Ok((name.to_owned(), index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dimension_and_an_index() {
        assert_eq!(at("time=3"), Ok(("time".to_owned(), 3)));
        assert_eq!(at("a=b=0"), Ok(("a=b".to_owned(), 0)));
        for text in ["time", "=1", "time=", "time=-1", "time=x", ""] {
            assert!(at(text).unwrap_err().contains("DIM=INDEX"), "{text}");
        }
    }
}
