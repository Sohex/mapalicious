//! The command line.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use mapalicious::Orientation;

use crate::selection::{self, Selection};
use crate::style::{self, Colormap, Style, Values};

#[derive(Debug, Parser)]
#[command(name = "mapalicious", version)]
/// Draw a world map from an equirectangular image.
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    Render(RenderArgs),
    Info(InfoArgs),
}

/// Say what a file holds.
///
/// For a NetCDF file: its variables, which of them lie on a latitude-longitude
/// grid and could be drawn, how the latitudes and longitudes were found, and
/// what there is to choose. For a PNG or JPEG: its size, and whether it is
/// twice as wide as tall, as an equirectangular picture is.
#[derive(Debug, Args)]
#[command(after_help = "Example:\n  mapalicious info world.nc --var temperature --at time=0")]
pub(crate) struct InfoArgs {
    /// A NetCDF, PNG or JPEG file, told apart by content
    #[arg(value_name = "FILE")]
    pub(crate) input: PathBuf,

    #[command(flatten)]
    pub(crate) netcdf: NetcdfArgs,
}

/// Which part of a NetCDF file to take.
#[derive(Debug, Args)]
pub(crate) struct NetcdfArgs {
    /// The variable of a NetCDF file to take
    #[arg(long, value_name = "NAME")]
    pub(crate) var: Option<String>,

    /// Take index INDEX, counting from 0, along dimension DIM of a NetCDF file.
    /// May be repeated
    #[arg(long, value_name = "DIM=INDEX", value_parser = selection::at)]
    pub(crate) at: Vec<(String, u64)>,

    /// The NetCDF variable holding the latitudes, if it is not found
    #[arg(long, value_name = "NAME")]
    pub(crate) lat_var: Option<String>,

    /// The NetCDF variable holding the longitudes, if it is not found
    #[arg(long, value_name = "NAME")]
    pub(crate) lon_var: Option<String>,

    /// A TOML file saving these choices for a NetCDF file, with the keys var,
    /// at, lat-var, lon-var, colormap, range and values. The command line wins
    #[arg(long, value_name = "FILE")]
    pub(crate) input_config: Option<PathBuf>,
}

impl NetcdfArgs {
    pub(crate) fn selection(&self) -> Selection {
        Selection {
            var: self.var.clone(),
            at: self.at.clone(),
            lat_var: self.lat_var.clone(),
            lon_var: self.lon_var.clone(),
        }
    }
}

/// Draw a map on the tetrahedral rectangle.
///
/// The input is a grid in a NetCDF file, or a PNG or JPEG picture of the whole
/// globe in the equirectangular layout: twice as wide as it is tall, north at the top, longitude -180 at the
/// left edge and 180 at the right. Greyscale, palette and 16-bit pictures are
/// read as 8-bit colour, and transparent parts are blended onto white. Colour
/// profiles are ignored.
///
/// A NetCDF grid is placed by its own latitudes and longitudes. Its values are
/// coloured by a colour map, and where it has none, or does not reach, the map
/// shows its background. A variable that names its classes, or holds a few whole
/// numbers and no units, is taken for categories, and never blended.
///
/// The orientation says how the globe is turned under the map. Give it as a
/// file or a quaternion; with neither, the globe is left in its rest position.
#[derive(Debug, Args)]
#[command(after_help = "Examples:\n  \
    mapalicious render world.png --orientation o.json --width 4000 -o map.png\n  \
    mapalicious render sst.nc --var sst --at time=0 --colormap blue-red \
    --range=-2,30 -o sst.png\n\n\
    Colour maps: viridis (CC0, by Smith, van der Walt and Firing); blue-red\n\
    includes color specifications and designs developed by Cynthia Brewer\n\
    (http://colorbrewer.org/); okabe-ito, by Okabe and Ito.")]
pub(crate) struct RenderArgs {
    /// The world: a NetCDF, PNG or JPEG file, told apart by content
    #[arg(value_name = "INPUT")]
    pub(crate) input: PathBuf,

    /// Where to write the map: a .png, .jpg or .jpeg file
    #[arg(short, long, value_name = "FILE")]
    pub(crate) output: PathBuf,

    /// Orientation file (JSON)
    #[arg(long, value_name = "FILE", conflicts_with = "quaternion")]
    pub(crate) orientation: Option<PathBuf>,

    /// Orientation as a quaternion, such as 0.5,-0.5,0.5,0.5
    #[arg(long, value_name = "W,X,Y,Z", value_parser = quaternion, allow_hyphen_values = true)]
    pub(crate) quaternion: Option<Orientation>,

    /// Longitude at the middle of the picture, if it is not 0. A NetCDF file
    /// gives its own longitudes
    #[arg(
        long,
        value_name = "DEG",
        value_parser = degrees,
        allow_negative_numbers = true
    )]
    pub(crate) center_lon: Option<f64>,

    /// Width of the map in pixels [default: 4000]
    #[arg(long, value_name = "PIXELS", allow_negative_numbers = true)]
    pub(crate) width: Option<usize>,

    /// Samples along each side of a pixel, 1 to 8 [default: chosen to suit the
    /// sizes of the input and the map]
    #[arg(long, value_name = "N", allow_negative_numbers = true)]
    pub(crate) supersample: Option<usize>,

    /// Degrees between graticule lines [default: 30]
    #[arg(
        long,
        value_name = "DEG",
        conflicts_with = "no_graticule",
        allow_negative_numbers = true
    )]
    pub(crate) graticule: Option<f64>,

    /// Leave out the lines of latitude and longitude
    #[arg(long)]
    pub(crate) no_graticule: bool,

    /// Leave out the line around the edge of the map. The tetrahedral rectangle
    /// fills the whole picture, so for now there is no such line
    #[arg(long)]
    pub(crate) no_outline: bool,

    #[command(flatten)]
    pub(crate) netcdf: NetcdfArgs,

    /// The colour map for a NetCDF grid [default: viridis, or okabe-ito for
    /// categories]
    #[arg(long, value_name = "NAME")]
    pub(crate) colormap: Option<Colormap>,

    /// The values at the two ends of the colour map [default: those of the
    /// data]. Beyond them are the end colours
    #[arg(long, value_name = "MIN,MAX", value_parser = style::range, allow_hyphen_values = true)]
    pub(crate) range: Option<[f64; 2]>,

    /// What the numbers of a NetCDF grid are, if it is mistaken
    #[arg(long, value_name = "KIND")]
    pub(crate) values: Option<Values>,
}

impl RenderArgs {
    pub(crate) fn style(&self) -> Style {
        Style {
            colormap: self.colormap,
            range: self.range,
            values: self.values,
        }
    }
}

fn degrees(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(value) if value.is_finite() => Ok(value),
        _ => Err("expected a number of degrees".to_owned()),
    }
}

fn quaternion(text: &str) -> Result<Orientation, String> {
    let parts: Vec<f64> = text
        .split(',')
        .map(|part| part.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|_| "expected four numbers separated by commas".to_owned())?;
    let &[w, x, y, z] = parts.as_slice() else {
        return Err(format!(
            "expected four numbers separated by commas, not {}",
            parts.len()
        ));
    };
    Orientation::new(w, x, y, z)
        .ok_or_else(|| "the numbers must be finite and not all zero".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quaternion_is_read_in_order_and_normalised() {
        let got = quaternion("2, -2,2,-2").unwrap().quaternion();
        assert_eq!(
            got.map(f64::to_bits),
            [0.5, -0.5, 0.5, -0.5].map(f64::to_bits)
        );
        let got = quaternion("0,0,3,4").unwrap().quaternion();
        assert!((got[2] - 0.6).abs() < 1e-15 && (got[3] - 0.8).abs() < 1e-15);
    }

    #[test]
    fn a_bad_quaternion_says_what_was_wanted() {
        for (text, want) in [
            ("1,0,0", "not 3"),
            ("1,0,0,0,0", "not 5"),
            ("1,0,x,0", "four numbers"),
            ("", "four numbers"),
            ("0,0,0,0", "not all zero"),
            ("nan,0,0,0", "finite"),
            ("inf,0,0,0", "finite"),
        ] {
            let got = quaternion(text).unwrap_err();
            assert!(got.contains(want), "{text}: {got}");
        }
    }

    #[test]
    fn degrees_must_be_finite() {
        assert_eq!(
            degrees("-90.5").map(f64::to_bits),
            Ok((-90.5_f64).to_bits())
        );
        for text in ["nan", "inf", "east"] {
            assert!(degrees(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_command_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
