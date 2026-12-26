//! `--input-config`: the choices for a kind of NetCDF file, saved.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::de::Error;
use serde::{Deserialize, Deserializer};

use crate::land_test::LandTest;
use crate::style::{Colormap, Style, Values, check_range};
use crate::{Failure, Selection};

/// Far longer than any set of choices.
const MAX_BYTES: u64 = 1 << 16;

/// The keys are the options of the command line, without their dashes.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct InputConfig {
    var: Option<String>,
    #[serde(default)]
    at: BTreeMap<String, u64>,
    lat_var: Option<String>,
    lon_var: Option<String>,
    colormap: Option<Colormap>,
    range: Option<[f64; 2]>,
    values: Option<Values>,
    /// A relative path is from the config's own directory.
    pub(crate) land_file: Option<PathBuf>,
    pub(crate) land_var: Option<String>,
    #[serde(default, deserialize_with = "land_test")]
    pub(crate) land_when: Option<LandTest>,
}

fn land_test<'de, D: Deserializer<'de>>(from: D) -> Result<Option<LandTest>, D::Error> {
    String::deserialize(from)?
        .parse()
        .map(Some)
        .map_err(|e| Error::custom(format!("land-when: {e}")))
}

impl InputConfig {
    pub(crate) fn read(path: &Path) -> Result<Self, Failure> {
        let fail = |why: String| Failure::Failed(format!("{}: {why}", path.display()));
        let mut text = String::new();
        File::open(path)
            .and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut text))
            .map_err(|e| fail(format!("cannot read the input config: {e}")))?;
        if text.len() as u64 > MAX_BYTES {
            return Err(fail("too long to be an input config".to_owned()));
        }
        let mut config = Self::parse(&text).map_err(fail)?;
        config.land_file = config.land_file.map(|file| {
            // An absolute one replaces the directory.
            path.parent().unwrap_or(Path::new("")).join(file)
        });
        Ok(config)
    }

    fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|e| e.to_string().trim_end().to_owned())?;
        if let Some(range) = config.range {
            check_range(range).map_err(|e| format!("range: {e}"))?;
        }
        Ok(config)
    }

    /// The choices to go by: the command line's, and these where it says
    /// nothing.
    pub(crate) fn under(self, selection: Selection, style: Style) -> (Selection, Style) {
        let mut at: Vec<(String, u64)> = self
            .at
            .into_iter()
            .filter(|(name, _)| !selection.at.iter().any(|(flag, _)| flag == name))
            .collect();
        at.extend(selection.at);
        (
            Selection {
                var: selection.var.or(self.var),
                at,
                lat_var: selection.lat_var.or(self.lat_var),
                lon_var: selection.lon_var.or(self.lon_var),
            },
            Style {
                colormap: style.colormap.or(self.colormap),
                range: style.range.or(self.range),
                values: style.values.or(self.values),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &str = r#"
var = "sst"
at = { time = 3, level = 1 }
lat-var = "y"
lon-var = "x"
colormap = "blue-red"
range = [-2, 30.5]
values = "continuous"
land-file = "land.nc"
land-var = "lsm"
land-when = ">= 0.5"
"#;

    #[allow(clippy::unnecessary_wraps, reason = "every key is optional")]
    fn owned(name: &str) -> Option<String> {
        Some(name.to_owned())
    }

    #[test]
    fn every_key_is_read() {
        let (selection, style) = InputConfig::parse(ALL)
            .unwrap()
            .under(Selection::default(), Style::default());
        let want = Selection {
            var: owned("sst"),
            at: vec![("level".to_owned(), 1), ("time".to_owned(), 3)],
            lat_var: owned("y"),
            lon_var: owned("x"),
        };
        assert_eq!(selection, want);
        let want = Style {
            colormap: Some(Colormap::BlueRed),
            range: Some([-2.0, 30.5]),
            values: Some(Values::Continuous),
        };
        assert_eq!(style, want);
    }

    #[test]
    fn the_land_keys_are_read() {
        let config = InputConfig::parse(ALL).unwrap();
        assert_eq!(config.land_file, Some(PathBuf::from("land.nc")));
        assert_eq!(config.land_var, owned("lsm"));
        assert_eq!(config.land_when, Some(">= 0.5".parse().unwrap()));
    }

    #[test]
    fn the_command_line_wins_key_by_key() {
        let flags = Selection {
            var: owned("ice"),
            at: vec![("time".to_owned(), 0)],
            lat_var: owned("a"),
            lon_var: owned("b"),
        };
        let style = Style {
            colormap: Some(Colormap::OkabeIto),
            range: Some([1.0, 2.0]),
            values: Some(Values::Categories),
        };
        let (selection, got) = InputConfig::parse(ALL).unwrap().under(flags.clone(), style);
        let want = Selection {
            // The level is still the file's.
            at: vec![("level".to_owned(), 1), ("time".to_owned(), 0)],
            ..flags
        };
        assert_eq!(selection, want);
        assert_eq!(got, style);
    }

    #[test]
    fn what_is_wrong_is_named() {
        for (text, want) in [
            ("colour = \"viridis\"", "unknown field `colour`"),
            ("lat_var = \"y\"", "unknown field `lat_var`"),
            ("colormap = \"rainbow\"", "rainbow"),
            ("values = \"classes\"", "classes"),
            ("at = { time = -1 }", "-1"),
            ("range = [1]", "range"),
            ("range = [4, 4]", "range: the two ends"),
            ("range = [0, inf]", "range: the ends"),
            ("var = ", "var"),
            (
                "land-when = \"about 1\"",
                "land-when: expected a comparison",
            ),
            ("land-when = 1", "land-when"),
            ("land_var = \"lsm\"", "unknown field `land_var`"),
        ] {
            let got = InputConfig::parse(text).unwrap_err();
            assert!(got.contains(want), "{text}: {got}");
        }
        assert_eq!(InputConfig::parse(""), Ok(InputConfig::default()));
    }
}
