//! The command line.

use std::path::PathBuf;

use clap::builder::{PossibleValue, PossibleValuesParser, TypedValueParser};
use clap::{Args, Parser, Subcommand, ValueEnum};
use mapalicious::{
    Frame, FrameChoice, MissizedScope, Orientation, Priority, ProjectionKind, SCALES, Slide,
};

use crate::Failure;
use crate::land_test::LandTest;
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
    Mask(MaskArgs),
    Solve(SolveArgs),
    Measure(MeasureArgs),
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
    /// at, lat-var, lon-var, colormap, range, values, land-file, land-var and
    /// land-when. The command line wins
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

/// What `--ice` may say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum IceChoice {
    Land,
    Sea,
}

/// Where to learn what is land. With none of these, the input decides: a NetCDF
/// file by the variable that says it is land, a picture by its transparency or
/// else by the look of it.
#[derive(Debug, Args)]
#[allow(clippy::doc_markdown, reason = "help is shown as it is written")]
pub(crate) struct LandArgs {
    /// A mask: a black-and-white picture, land white and sea black, laid out as
    /// the input is; or a NetCDF file, read as with --land-file
    #[arg(
        long,
        value_name = "FILE",
        conflicts_with_all = ["land_file", "sea_level", "sea_color"]
    )]
    pub(crate) mask: Option<PathBuf>,

    /// The NetCDF file that says where land is [default: a NetCDF input]
    #[arg(long, value_name = "FILE", conflicts_with_all = ["sea_level", "sea_color"])]
    pub(crate) land_file: Option<PathBuf>,

    /// The NetCDF variable that says where land is [default: the only one whose
    /// CF standard_name is land_binary_mask or land_area_fraction]
    #[arg(long, value_name = "NAME", conflicts_with_all = ["sea_level", "sea_color"])]
    pub(crate) land_var: Option<String>,

    /// Which of its values are land: ==, !=, <, <=, > or >= and a number, or
    /// `in` and a list such as "in 1,2,5". Quote it. A variable with one of the
    /// standard_names above needs none
    #[arg(
        long,
        value_name = "TEST",
        allow_hyphen_values = true,
        conflicts_with_all = ["sea_level", "sea_color"]
    )]
    pub(crate) land_when: Option<LandTest>,

    /// For a greyscale height map: levels above N are land, the rest sea. In the
    /// picture's own levels as stored, 0 to 255, or 0 to 65535 for a 16-bit one
    #[arg(long, value_name = "N", conflicts_with = "sea_color")]
    pub(crate) sea_level: Option<u16>,

    /// The colour of the sea in the picture, such as "#1e3c78" or 30,60,120.
    /// Every other colour is land
    #[arg(long, value_name = "COLOUR", value_parser = colour)]
    pub(crate) sea_color: Option<[u8; 3]>,

    /// How far each of red, green and blue may be from --sea-color and still be
    /// sea, 0 to 255 [default: 16]
    #[arg(long, value_name = "N", requires = "sea_color")]
    pub(crate) sea_tolerance: Option<u8>,

    /// Do not take the picture's transparency for its sea
    #[arg(long)]
    pub(crate) ignore_alpha: bool,

    /// What to take ice for, in a mask found by the look of a picture: the pale
    /// areas that run far along the sea [default: land where it ends sharply at
    /// the water, sea where it fades into it]. The confidence stays the same
    #[arg(
        long,
        value_enum,
        value_name = "LAND|SEA",
        conflicts_with_all = [
            "mask", "land_file", "land_var", "land_when", "sea_level", "sea_color"
        ]
    )]
    pub(crate) ice: Option<IceChoice>,

    /// Take the mask found by the look of the picture even if it is not to be
    /// trusted
    #[arg(
        long,
        conflicts_with_all = [
            "mask", "land_file", "land_var", "land_when", "sea_level", "sea_color"
        ]
    )]
    pub(crate) accept_low_confidence: bool,
}

/// Write the land mask of a world: what is land and what is sea.
///
/// The mask is a black-and-white PNG, land white and sea black, equirectangular,
/// with longitude -180 at the left edge. --mask reads it back exactly.
///
/// It comes from the first of these that there is: --mask, --land-file or a
/// NetCDF input; the picture's transparency, where much of it is clear, some is
/// solid and hardly any is between (solid is land); --sea-level; --sea-color.
/// Lakes stay as the source has them.
///
/// With none of those, land and sea are told apart by the look of the picture,
/// and small lakes are land. Ice is land unless it fades into the water, which
/// --ice overrules. How sure that is gets printed as a number from 0
/// to 1. Below 0.6 no mask is written, only any --preview; look at it, and then
/// give one of the options above, or --accept-low-confidence.
///
/// In a NetCDF grid, cells with no data, and places a regional grid does not
/// reach, are sea: nothing says there is land there to keep whole.
#[derive(Debug, Args)]
#[command(after_help = "Examples:\n  \
    mapalicious mask world.png -o land.png --preview check.png\n  \
    mapalicious mask heights.png --sea-level 96 -o land.png\n  \
    mapalicious mask world.nc --land-var surface_class --land-when \"== 1\" -o land.png")]
pub(crate) struct MaskArgs {
    /// The world: a NetCDF, PNG or JPEG file, told apart by content
    #[arg(value_name = "INPUT")]
    pub(crate) input: PathBuf,

    /// Where to write the mask: a .png file
    #[arg(short, long, value_name = "FILE")]
    pub(crate) output: PathBuf,

    /// Also write the picture with land and sea marked over it, to check them
    /// by eye: a .png, .jpg or .jpeg file. A NetCDF input is drawn by --var, or
    /// by the land variable
    #[arg(long, value_name = "FILE")]
    pub(crate) preview: Option<PathBuf>,

    #[command(flatten)]
    pub(crate) land: LandArgs,

    /// Longitude at the middle of the input pictures, if it is not 0. The mask
    /// written always has 0 there
    #[arg(
        long,
        value_name = "DEG",
        value_parser = degrees,
        allow_negative_numbers = true
    )]
    pub(crate) center_lon: Option<f64>,

    #[command(flatten)]
    pub(crate) netcdf: NetcdfArgs,
}

/// Find the orientation that keeps land off the map's cuts and out of its
/// distortion, and write it to an orientation file for render --orientation.
///
/// What is land comes from --mask or the input, as for the mask command, which
/// says how. A mask found by the look of a picture that is not to be trusted
/// stops the command, unless given --accept-low-confidence.
///
/// For the tetrahedral rectangle, the search tries 40,000 random orientations
/// and refines the best of them. It looks for true shapes on land, with at most
/// 11% of the map's border on land and at most 9% missized land in the worst
/// area (see --max-missized and --missized-scope), and says when it had to
/// allow more.
/// A wide frame is slid to have the least land near its two ends, with at most
/// half a percent more of the border on land than the least any slide has.
/// Of the answer and the same upside down, it gives the one with north more
/// nearly up over the land. The same seed gives the same answer.
///
/// For the Dymaxion, 1,500 ways of turning the icosahedron are tried. For each
/// of the 32 whose sides lie most over the sea, a net is chosen that tears
/// little land and fills its page, and the icosahedron is turned a little more
/// to suit it. The best of those is kept.
///
/// The other projections only turn about the poles, and every whole degree is
/// tried for the meridian in the middle: the one which cuts through least land.
/// The polar Lambert plate is cut along the equator whatever that meridian is,
/// and takes the one that winkel-tripel takes. For the butterfly, every half
/// degree of its vertex and each of its four joins are tried.
#[derive(Debug, Args)]
#[command(after_help = "Examples:\n  \
    mapalicious solve world.png -o orientation.json --preview check.png\n  \
    mapalicious solve world.png --mask land.png -o orientation.json\n  \
    mapalicious solve world.nc --land-var surface_class --land-when \"== 1\" -o o.json")]
pub(crate) struct SolveArgs {
    /// The world: a NetCDF, PNG or JPEG file, told apart by content
    #[arg(value_name = "INPUT")]
    pub(crate) input: PathBuf,

    /// Where to write the orientation: a .json file
    #[arg(short, long, value_name = "FILE")]
    pub(crate) output: PathBuf,

    /// Also write the picture with land and sea marked over it, to check them
    /// by eye: a .png, .jpg or .jpeg file
    #[arg(long, value_name = "FILE")]
    pub(crate) preview: Option<PathBuf>,

    #[command(flatten)]
    pub(crate) land: LandArgs,

    /// Longitude at the middle of the input pictures, if it is not 0. Give
    /// render the same
    #[arg(
        long,
        value_name = "DEG",
        value_parser = degrees,
        allow_negative_numbers = true
    )]
    pub(crate) center_lon: Option<f64>,

    /// Which random numbers to search with [default: 0]
    #[arg(long, value_name = "N")]
    pub(crate) seed: Option<u64>,

    /// Random orientations to start from [default: 40000, or 1500 for the
    /// Dymaxion]
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=10_000_000))]
    pub(crate) trials: Option<u32>,

    /// Which map to solve for [default: tetra-rect]
    #[arg(long, value_name = "NAME", value_parser = projections())]
    pub(crate) projection: Option<ProjectionKind>,

    /// Solve for every projection, writing one file for each, named after the
    /// output with the projection added: o.json gives o-tetra-rect.json,
    /// o-equal-earth.json and so on
    #[arg(long, conflicts_with = "projection")]
    pub(crate) all: bool,

    /// The frame of the tetrahedral rectangle: auto takes the better of the two
    /// for this world, classic is the sqrt(3) by 1 one, and wide is 2 by
    /// sqrt(3)/2, slid to suit [default: auto]
    #[arg(long, value_name = "NAME")]
    pub(crate) frame: Option<FrameSought>,

    #[arg(
        long,
        value_name = "PERCENT",
        value_parser = missized,
        allow_negative_numbers = true,
        help = max_missized_help()
    )]
    pub(crate) max_missized: Option<f64>,

    #[arg(long, value_name = "NAME", help = missized_scope_help())]
    pub(crate) missized_scope: Option<ScopeSought>,

    /// What comes first on the tetrahedral rectangle, among answers within the
    /// limits: shapes is true shapes, and cuts is the fewest cuts across land
    /// [default: shapes].
    ///
    /// The order: what you choose (--frame, --max-missized, --missized-scope);
    /// then the limits, that one and at most 11% of the cut on land, both
    /// loosened and then dropped if nothing is within them; then this; then,
    /// for the wide frame, a slide with little land near its ends; then north
    /// up.
    #[arg(long, value_name = "NAME", verbatim_doc_comment)]
    pub(crate) priority: Option<PrioritySought>,

    #[command(flatten)]
    pub(crate) netcdf: NetcdfArgs,
}

/// What `solve --max-missized` means, under either scope.
fn max_missized_help() -> String {
    let [local, global] =
        [MissizedScope::Local, MissizedScope::Global].map(|scope| scope.default_limit() * 100.0);
    let (over, under) = (SCALES.0.recip(), SCALES.1.recip());
    format!(
        "Missized land is land drawn over {over:.2} or under {under:.2} times the map's usual \
         scale, by area; this is the most of it allowed on the tetrahedral rectangle, in percent, \
         from 0.1 to 50. With local, the most of the worst area that may be missized land. With \
         global, the most of all the land that may be missized. Less of it means more cuts or \
         worse shapes [default: {local} for local, {global} for global]"
    )
}

/// What each scope counts.
fn missized_scope_help() -> String {
    format!(
        "What --max-missized is a share of. local: the missized land of whichever area has most, \
         as a share of that whole area. global: all the missized land, as a share of all land. \
         Neither limits land that is off by less than it takes to be missized [default: {}]",
        MissizedScope::default().name()
    )
}

/// What `solve --missized-scope` may say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum ScopeSought {
    Local,
    Global,
}

impl From<ScopeSought> for MissizedScope {
    fn from(sought: ScopeSought) -> Self {
        match sought {
            ScopeSought::Global => Self::Global,
            ScopeSought::Local => Self::Local,
        }
    }
}

/// What `solve --priority` may say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum PrioritySought {
    Shapes,
    Cuts,
}

impl From<PrioritySought> for Priority {
    fn from(sought: PrioritySought) -> Self {
        match sought {
            PrioritySought::Shapes => Self::Shapes,
            PrioritySought::Cuts => Self::Cuts,
        }
    }
}

/// What `solve --frame` may say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum FrameSought {
    Auto,
    Classic,
    Wide,
}

impl From<FrameSought> for FrameChoice {
    fn from(sought: FrameSought) -> Self {
        match sought {
            FrameSought::Auto => Self::Auto,
            FrameSought::Classic => Self::Classic,
            FrameSought::Wide => Self::Wide,
        }
    }
}

/// What `--frame` may say of a map to be drawn or judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum FrameName {
    Classic,
    Wide,
}

/// The frame of a map that no orientation file says it of.
#[derive(Debug, Args)]
pub(crate) struct FrameArgs {
    /// The frame of the tetrahedral rectangle: classic, sqrt(3) by 1, or wide,
    /// 2 by sqrt(3)/2. An orientation file says its own [default: classic]
    #[arg(long, value_name = "NAME", conflicts_with = "orientation")]
    pub(crate) frame: Option<FrameName>,

    /// How far the wide frame is slid sideways, in sides of the tetrahedron, at
    /// least 0 and less than 2 [default: 0]
    #[arg(
        long,
        value_name = "N",
        requires = "frame",
        allow_negative_numbers = true,
        value_parser = slide
    )]
    pub(crate) slide: Option<Slide>,
}

impl FrameArgs {
    /// The frame that was asked for, if one was.
    pub(crate) fn frame(&self) -> Result<Option<Frame>, Failure> {
        match (self.frame, self.slide) {
            (Some(FrameName::Classic), Some(_)) => Err(Failure::Usage(
                "--slide is for --frame wide; the classic frame does not slide".to_owned(),
            )),
            (Some(FrameName::Classic), None) => Ok(Some(Frame::Classic)),
            (Some(FrameName::Wide), slide) => Ok(Some(Frame::Wide(slide.unwrap_or_default()))),
            // clap has --slide ask for --frame.
            (None, _) => Ok(None),
        }
    }
}

fn slide(text: &str) -> Result<Slide, String> {
    let number = text.parse().ok();
    number
        .and_then(Slide::new)
        .ok_or_else(|| "expected a number at least 0 and less than 2".to_owned())
}

/// Judge a map by the six measures of Goldberg and Gott (2007): isotropy, area,
/// flexion, skewness, distances and cuts. Less is better in all of them.
///
/// Without an input, only the whole globe is measured, which is the
/// projection's own and the same however the globe is turned. With one, its
/// land is measured too, for the orientation given. What is land comes from
/// --mask or the input, as for the mask command, which says how.
///
/// The solver does not use these.
#[derive(Debug, Args)]
#[command(
    mut_group("LandArgs", |group| group.requires("input")),
    mut_group("NetcdfArgs", |group| group.requires("input")),
    after_help = "Examples:\n  \
    mapalicious measure\n  \
    mapalicious measure world.png --mask land.png --orientation o.json\n  \
    mapalicious measure world.png --orientation o.json --json"
)]
pub(crate) struct MeasureArgs {
    /// The world: a NetCDF, PNG or JPEG file, told apart by content
    #[arg(value_name = "INPUT")]
    pub(crate) input: Option<PathBuf>,

    /// Orientation file (JSON) to measure the land for
    #[arg(
        long,
        value_name = "FILE",
        requires = "input",
        conflicts_with = "quaternion"
    )]
    pub(crate) orientation: Option<PathBuf>,

    /// Orientation as a quaternion, such as 0.5,-0.5,0.5,0.5
    #[arg(
        long,
        value_name = "W,X,Y,Z",
        requires = "input",
        value_parser = quaternion,
        allow_hyphen_values = true
    )]
    pub(crate) quaternion: Option<Orientation>,

    /// Print JSON instead of a table
    #[arg(long)]
    pub(crate) json: bool,

    /// Which map to judge [default: the orientation file's, or else tetra-rect]
    #[arg(long, value_name = "NAME", value_parser = projections())]
    pub(crate) projection: Option<ProjectionKind>,

    #[command(flatten)]
    pub(crate) shape: FrameArgs,

    #[command(flatten)]
    pub(crate) land: LandArgs,

    /// Longitude at the middle of the input pictures, if it is not 0
    #[arg(
        long,
        value_name = "DEG",
        requires = "input",
        value_parser = degrees,
        allow_negative_numbers = true
    )]
    pub(crate) center_lon: Option<f64>,

    #[command(flatten)]
    pub(crate) netcdf: NetcdfArgs,
}

/// Draw a map.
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
/// An orientation file also says which projection it is for.
#[derive(Debug, Args)]
#[command(after_help = "Examples:\n  \
    mapalicious render world.png --orientation o.json --width 4000 -o map.png\n  \
    mapalicious render sst.nc --var sst --at time=0 --colormap blue-red \
    --range=-2,30 -o sst.png\n\n\
    Colour maps: viridis (CC0, by Smith, van der Walt and Firing); blue-red\n\
    includes color specifications and designs developed by Cynthia Brewer\n\
    (http://colorbrewer.org/); okabe-ito, by Okabe and Ito.")]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch of its own")]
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

    /// Which map to draw [default: the orientation file's, or else tetra-rect]
    #[arg(long, value_name = "NAME", value_parser = projections())]
    pub(crate) projection: Option<ProjectionKind>,

    /// Draw every projection, writing one file for each, named after the output
    /// with the projection added: map.png gives map-tetra-rect.png,
    /// map-equal-earth.png and so on. --orientation o.json then reads
    /// o-tetra-rect.json and so on, as solve --all writes them
    #[arg(long, conflicts_with = "projection")]
    pub(crate) all: bool,

    #[command(flatten)]
    pub(crate) shape: FrameArgs,

    /// Leave what is off the map transparent, in a .png output
    #[arg(long)]
    pub(crate) transparent: bool,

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
    /// fills the whole picture, so it has no such line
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

/// The projections' names, each explained in --help.
fn projections() -> impl TypedValueParser<Value = ProjectionKind> {
    let values = ProjectionKind::ALL.map(|kind| PossibleValue::new(kind.name()).help(kind.title()));
    PossibleValuesParser::new(values)
        .map(|name| ProjectionKind::from_name(&name).expect("one of the values"))
}

/// The least and most that --max-missized takes, in percent. Below the least,
/// a number was more likely meant as a share.
const MISSIZED: (f64, f64) = (0.1, 50.0);

fn missized(text: &str) -> Result<f64, String> {
    let (least, most) = MISSIZED;
    match text.parse::<f64>() {
        Ok(value) if value > 0.0 && value < least => Err(format!(
            "this is a number of percent, at least {least}: for a share of {value} in 1, \
             give {}",
            // Without what the product adds in the last bits.
            (value * 1e6).round() / 1e4
        )),
        Ok(value) if (least..=most).contains(&value) => Ok(value),
        _ => Err(format!(
            "expected a number of percent from {least} to {most}, such as 1"
        )),
    }
}

fn degrees(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(value) if value.is_finite() => Ok(value),
        _ => Err("expected a number of degrees".to_owned()),
    }
}

/// `#rrggbb`, with or without the `#`, or `r,g,b`.
fn colour(text: &str) -> Result<[u8; 3], String> {
    let wanted = || "expected a colour such as #1e3c78 or 30,60,120".to_owned();
    let parts: Vec<&str> = text.split(',').collect();
    let channels = if let [r, g, b] = parts[..] {
        [r, g, b].map(|part| part.trim().parse().ok())
    } else {
        let hex = text.strip_prefix('#').unwrap_or(text);
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(wanted());
        }
        [0, 2, 4].map(|at| u8::from_str_radix(&hex[at..at + 2], 16).ok())
    };
    match channels {
        [Some(r), Some(g), Some(b)] => Ok([r, g, b]),
        _ => Err(wanted()),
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
    fn a_colour_is_hexadecimal_or_three_numbers() {
        for text in ["#1e3C78", "1E3c78", "30,60,120", "30, 60, 120"] {
            assert_eq!(colour(text), Ok([30, 60, 120]), "{text}");
        }
        for text in [
            "", "#12345", "#1234567", "#12345g", "#+1+2+3", "1,2", "1,2,3,4", "1,2,256", "a,b,c",
            "éé", "blue",
        ] {
            assert!(colour(text).unwrap_err().contains("colour"), "{text}");
        }
    }

    #[test]
    fn the_limit_is_a_number_of_percent() {
        for (text, want) in [("1", 1.0), ("0.1", 0.1), ("50", 50.0), ("2.5", 2.5)] {
            assert_eq!(missized(text), Ok(want), "{text}");
        }
        let hint = missized("0.03").unwrap_err();
        assert!(
            hint.contains("percent") && hint.contains("give 3"),
            "{hint}"
        );
        assert!(missized("0.07").unwrap_err().ends_with("give 7"));
        for text in ["0", "-1", "nan", "inf", "50.1", "101", "3%", "", "three"] {
            let got = missized(text).unwrap_err();
            assert!(got.contains("from 0.1 to 50"), "{text}: {got}");
            assert!(!got.contains('%'), "{got}");
        }
    }

    /// Not a `%` to be typed or read where the number goes.
    #[test]
    fn the_limits_value_is_named_without_a_percent_sign() {
        use clap::CommandFactory;
        let command = Cli::command();
        let solve = command.find_subcommand("solve").unwrap();
        let arg = (solve.get_arguments()).find(|a| a.get_long() == Some("max-missized"));
        let arg = arg.unwrap();
        assert_eq!(arg.get_value_names().unwrap(), ["PERCENT"]);
        assert!(!arg.get_help().unwrap().to_string().contains('%'));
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
