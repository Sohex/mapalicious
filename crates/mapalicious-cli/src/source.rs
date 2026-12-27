//! Finding out what is land: from a mask, a NetCDF variable or the picture, in
//! that order. Options that would have one overrule another are refused.

use std::path::{Path, PathBuf};

use image::DynamicImage;
use mapalicious::{DetectOptions, Detection, Ice, Image, LandMask, NotAMask, detect_land};

use crate::args::{IceChoice, LandArgs, NetcdfArgs};
use crate::config::InputConfig;
use crate::land_test::LandTest;
use crate::picture::{self, Picture};
use crate::style::Style;
use crate::{Failure, Selection, kind};

const TOLERANCE: u8 = 16;

/// What is asked for, from the command line and the input config.
pub(crate) struct Request<'a> {
    pub(crate) input: &'a Path,
    pub(crate) land: &'a LandArgs,
    pub(crate) netcdf: &'a NetcdfArgs,
    pub(crate) center_lon: Option<f64>,
    /// Whether the input's picture is wanted too.
    pub(crate) picture: bool,
}

pub(crate) struct Found {
    pub(crate) mask: LandMask,
    /// What the mask was made from.
    pub(crate) from: String,
    pub(crate) notes: Vec<String>,
    /// What was found by the look of the picture, if that is where the mask is
    /// from.
    pub(crate) detection: Option<Detection>,
    /// The input's picture, if it was wanted.
    pub(crate) picture: Option<Picture>,
    /// Every file that was read, so that none is written over.
    pub(crate) read: Vec<PathBuf>,
}

/// The choices, with what the input config adds where the command line says
/// nothing.
struct Choices {
    selection: Selection,
    style: Style,
    land_file: Option<PathBuf>,
    land_var: Option<String>,
    land_when: Option<LandTest>,
    /// Whether an input config speaks of land, and so is for this command
    /// whatever the input is.
    config_names_land: bool,
}

impl Choices {
    fn new(land: &LandArgs, netcdf: &NetcdfArgs) -> Result<Self, Failure> {
        let mut choices = Self {
            selection: netcdf.selection(),
            style: Style::default(),
            land_file: land.land_file.clone(),
            land_var: land.land_var.clone(),
            land_when: land.land_when.clone(),
            config_names_land: false,
        };
        let Some(path) = &netcdf.input_config else {
            return Ok(choices);
        };
        let config = InputConfig::read(path)?;
        choices.config_names_land =
            config.land_file.is_some() || config.land_var.is_some() || config.land_when.is_some();
        // Another way of telling land, asked for by name, sets the config's
        // aside.
        if land.sea_level.is_none() && land.sea_color.is_none() {
            if land.mask.is_none() {
                choices.land_file = choices.land_file.or(config.land_file.clone());
            }
            // Its variable and test are for NetCDF, not for a mask picture.
            if land.mask.as_deref().is_none_or(kind::is_netcdf_file) {
                choices.land_var = choices.land_var.or(config.land_var.clone());
                choices.land_when = choices.land_when.or(config.land_when.clone());
            }
        }
        (choices.selection, choices.style) = config.under(choices.selection, choices.style);
        Ok(choices)
    }
}

/// Where the mask is to come from.
enum Source<'a> {
    Netcdf(&'a Path),
    MaskImage(&'a Path),
    /// The input picture itself.
    Picture,
}

fn source<'a>(
    request: &'a Request,
    choices: &'a Choices,
    netcdf_input: bool,
) -> Result<Source<'a>, Failure> {
    let input = request.input.display();
    let usage = |why: String| Err(Failure::Usage(why));
    let by_variable = choices.land_var.is_some() || choices.land_when.is_some();
    let by_picture = request.land.sea_level.is_some() || request.land.sea_color.is_some();
    if let Some(mask) = &request.land.mask {
        if kind::is_netcdf_file(mask) {
            return Ok(Source::Netcdf(mask));
        }
        if by_variable {
            return usage(format!(
                "{}: --land-var and --land-when are for a NetCDF mask, not a picture",
                mask.display()
            ));
        }
        return Ok(Source::MaskImage(mask));
    }
    if let Some(file) = &choices.land_file {
        return Ok(Source::Netcdf(file));
    }
    if netcdf_input {
        if by_picture {
            return usage(format!(
                "{input}: --sea-level and --sea-color are for pictures; for a NetCDF file use \
                 --land-var and --land-when, such as --land-when \"> 0\" for heights"
            ));
        }
        return Ok(Source::Netcdf(request.input));
    }
    if by_variable {
        return usage(format!(
            "{input}: --land-var and --land-when are for NetCDF; this input is a picture, so \
             give --land-file too"
        ));
    }
    Ok(Source::Picture)
}

/// Refuses options that nothing would read, and says of the files that are not
/// NetCDF what they were given for.
fn check(
    request: &Request,
    choices: &Choices,
    netcdf_input: bool,
    netcdf_land: bool,
) -> Result<(), Failure> {
    let input = request.input.display();
    let netcdf = request.netcdf;
    if netcdf_input && request.center_lon.is_some() {
        return Err(Failure::Usage(format!(
            "{input}: --center-lon is for pictures; a NetCDF file gives its own longitudes"
        )));
    }
    // It could easily be meant for --land-var, and passed over unheard.
    if netcdf_input && netcdf.var.is_some() && !request.picture {
        return Err(Failure::Usage(format!(
            "{input}: --var chooses what --preview draws; to choose the land variable use \
             --land-var"
        )));
    }
    // A file that cannot be read says so itself.
    if !netcdf_input && netcdf.var.is_some() && request.input.exists() {
        return Err(Failure::Usage(format!(
            "{input}: --var is for a NetCDF input"
        )));
    }
    let config = netcdf.input_config.is_some() && !choices.config_names_land;
    let chosen = netcdf.selection() != Selection::default() || config;
    if !netcdf_input && !netcdf_land && chosen && request.input.exists() {
        return Err(Failure::Usage(format!(
            "{input}: --at, --lat-var, --lon-var and --input-config are for NetCDF files"
        )));
    }
    Ok(())
}

/// What a picture gives: its mask, what made it, and the picture as drawn.
struct FromPicture {
    mask: LandMask,
    from: String,
    notes: Vec<String>,
    detection: Option<Detection>,
    picture: Picture,
}

/// The mask that a picture itself gives.
fn from_picture(request: &Request, image: DynamicImage) -> Result<FromPicture, Failure> {
    let (name, land) = (request.input.display(), request.land);
    let (width, height) = (image.width() as usize, image.height() as usize);
    let fail = |why: &dyn std::fmt::Display| Failure::Failed(format!("{name}: {why}"));
    let by_option = land.sea_level.is_some() || land.sea_color.is_some();
    let mut notes = Vec::new();
    if let Some(alpha) = picture::alpha(&image).filter(|_| !land.ignore_alpha) {
        if let Some(mask) = LandMask::from_alpha(width, height, &alpha).map_err(|e| fail(&e))? {
            if by_option {
                return Err(Failure::Usage(format!(
                    "{name}: its transparency already says what is land, which comes before \
                     --sea-level and --sea-color; add --ignore-alpha to use them instead"
                )));
            }
            return Ok(FromPicture {
                mask,
                from: format!("the transparency of {name}: solid is land, clear is sea"),
                notes,
                detection: None,
                picture: picture::to_rgb(image),
            });
        }
        if alpha.iter().any(|&a| a < u8::MAX) {
            notes.push(format!(
                "{name}: its transparency is not clear-cut enough to mean land and sea, so it \
                 is not used, and shows as white"
            ));
        }
    }
    if let Some(level) = land.sea_level {
        let grey = picture::grey(&image).ok_or_else(|| {
            Failure::Usage(format!(
                "{name}: --sea-level is for greyscale height maps, and this picture has colour"
            ))
        })?;
        let white = grey.white;
        if level > white {
            return Err(Failure::Usage(format!(
                "--sea-level {level}: {name} has levels 0 to {white}"
            )));
        }
        let above: Vec<bool> = grey.levels.iter().map(|&v| v > level).collect();
        return Ok(FromPicture {
            mask: LandMask::from_bools(width, height, &above).map_err(|e| fail(&e))?,
            from: format!("the heights of {name}: above level {level} of 0 to {white} is land"),
            notes,
            detection: None,
            picture: picture::to_rgb(image),
        });
    }
    if let Some(sea) = land.sea_color {
        let tolerance = land.sea_tolerance.unwrap_or(TOLERANCE);
        let picture = picture::to_rgb(image);
        let rgb = Image::new(width, height, &picture.rgb).map_err(|e| fail(&e))?;
        let mask = LandMask::from_sea_colour(&rgb, sea, tolerance);
        let [r, g, b] = sea;
        let from = format!(
            "the colour of {name}: within {tolerance} of #{r:02x}{g:02x}{b:02x} is sea, the \
             rest land"
        );
        return Ok(FromPicture {
            mask,
            from,
            notes,
            detection: None,
            picture,
        });
    }
    let picture = picture::to_rgb(image);
    let rgb = Image::new(width, height, &picture.rgb).map_err(|e| fail(&e))?;
    let mut options = DetectOptions::default();
    options.ice = match land.ice {
        None => Ice::Auto,
        Some(IceChoice::Land) => Ice::Land,
        Some(IceChoice::Sea) => Ice::Sea,
    };
    let detection = detect_land(&rgb, &options);
    if let Some(ice) = land.ice {
        notes.push(ice_note(ice, detection.has_ice()).to_owned());
    }
    Ok(FromPicture {
        mask: detection.mask.clone(),
        from: format!("the look of {name}"),
        notes,
        detection: Some(detection),
        picture,
    })
}

/// What to say of `--ice`: whether there was any ice for it to act on.
fn ice_note(ice: IceChoice, found: bool) -> &'static str {
    match (found, ice) {
        (false, _) => "no ice was found, so --ice changes nothing",
        (true, IceChoice::Land) => "ice is taken for land, as --ice asks",
        (true, IceChoice::Sea) => "ice is taken for sea, as --ice asks",
    }
}

/// The mask drawn in a picture of its own.
fn from_mask_image(path: &Path) -> Result<LandMask, Failure> {
    let name = path.display();
    let advice = "a mask is black and white, land white; for a height map give it as the input \
                  with --sea-level N, and for a picture with a coloured sea use --sea-color";
    let fail = |why: String| Failure::Failed(format!("{name}: not a mask: {why}; {advice}"));
    let image = picture::open(path)?;
    let (width, height) = (image.width() as usize, image.height() as usize);
    let (colours, white) = picture::colours(&image);
    let alpha = picture::alpha(&image).unwrap_or_default();
    LandMask::from_picture(width, height, colours, alpha, white).map_err(|e| match e {
        NotAMask::Transparent => Failure::Failed(format!(
            "{name}: not a mask: {e}; give it as the input to use its transparency, or save it \
             opaque"
        )),
        NotAMask::Colour | NotAMask::Greys(_) => fail(e.to_string()),
    })
}

fn shape_note(name: &Path, width: usize, height: usize) -> Option<String> {
    (width != 2 * height).then(|| {
        format!(
            "warning: {} is {width} x {height}, not twice as wide as tall, so it is probably \
             not an equirectangular picture of the whole globe",
            name.display()
        )
    })
}

#[cfg(feature = "netcdf")]
fn named(path: &Path) -> impl Fn(Failure) -> Failure {
    move |failure| match failure {
        Failure::Failed(why) => Failure::Failed(format!("{}: {why}", path.display())),
        Failure::Usage(why) => Failure::Usage(format!("{}: {why}", path.display())),
    }
}

/// Every `--at` must name a dimension of one of the files.
#[cfg(feature = "netcdf")]
fn check_at(selection: &Selection, files: &[&Path]) -> Result<(), Failure> {
    for (dimension, index) in &selection.at {
        let mut found = false;
        for &path in files {
            let file = crate::netcdf::Dataset::open(path).map_err(named(path))?;
            found |= file.has_dimension(dimension).map_err(named(path))?;
        }
        if !found {
            return Err(Failure::Usage(format!(
                "--at {dimension}={index}: there is no dimension {dimension}"
            )));
        }
    }
    Ok(())
}

/// The mask of a NetCDF file, and the variable it came from.
fn from_netcdf(
    path: &Path,
    choices: &Choices,
) -> Result<(LandMask, String, Vec<String>, String), Failure> {
    #[cfg(feature = "netcdf")]
    {
        let found = crate::netcdf::mask(
            path,
            choices.land_var.as_deref(),
            choices.land_when.as_ref(),
            &choices.selection,
        )
        .map_err(named(path))?;
        Ok((found.mask, found.from, found.notes, found.variable))
    }
    #[cfg(not(feature = "netcdf"))]
    {
        let _ = (&choices.land_var, &choices.land_when);
        Err(Failure::Failed(format!(
            "{}: {}",
            path.display(),
            kind::WITHOUT
        )))
    }
}

/// The picture of a NetCDF input: of `--var`, or else of the variable the mask
/// came from, if it came from this file.
fn grid_picture(
    path: &Path,
    choices: &Choices,
    land_variable: Option<String>,
) -> Result<(Picture, Vec<String>), Failure> {
    #[cfg(feature = "netcdf")]
    {
        let selection = Selection {
            var: choices.selection.var.clone().or(land_variable),
            ..choices.selection.clone()
        };
        let file = crate::netcdf::Dataset::open(path).map_err(named(path))?;
        let selection = file.narrowed(&selection).map_err(named(path))?;
        crate::netcdf::picture(path, &selection, &choices.style, crate::preview::MAP_WIDTH)
            .map_err(named(path))
    }
    #[cfg(not(feature = "netcdf"))]
    {
        let _ = (choices.style, land_variable);
        Err(Failure::Failed(format!(
            "{}: {}",
            path.display(),
            kind::WITHOUT
        )))
    }
}

pub(crate) fn find(request: &Request) -> Result<Found, Failure> {
    let choices = Choices::new(request.land, request.netcdf)?;
    let netcdf_input = kind::is_netcdf_file(request.input);
    let source = source(request, &choices, netcdf_input)?;
    let netcdf_land = matches!(source, Source::Netcdf(_));
    check(request, &choices, netcdf_input, netcdf_land)?;
    let center = request.center_lon.unwrap_or(0.0);

    let mut read = vec![request.input.to_owned()];
    read.extend(request.netcdf.input_config.clone());
    let mut notes = Vec::new();
    let mut picture = None;
    let mut detection = None;

    // A picture is read whatever the mask comes from, so that a bad one is
    // refused either way.
    let mut image = if netcdf_input {
        None
    } else {
        Some(picture::open(request.input)?)
    };
    if let Some(image) = &image {
        let (width, height) = (image.width() as usize, image.height() as usize);
        notes.extend(shape_note(request.input, width, height));
    }

    #[cfg(feature = "netcdf")]
    {
        let mut files = Vec::new();
        if netcdf_input {
            files.push(request.input);
        }
        if let Source::Netcdf(path) = source {
            files.push(path);
        }
        if !files.is_empty() {
            check_at(&choices.selection, &files)?;
        }
    }

    let (mask, from, land_variable) = match source {
        Source::Netcdf(path) => {
            read.push(path.to_owned());
            let (mask, from, more, variable) = from_netcdf(path, &choices)?;
            notes.extend(more);
            (mask, from, (path == request.input).then_some(variable))
        }
        Source::MaskImage(path) => {
            read.push(path.to_owned());
            let mask = from_mask_image(path)?;
            notes.extend(shape_note(path, mask.width(), mask.height()));
            let from = format!("the mask {}", path.display());
            (mask.recentred(center), from, None)
        }
        Source::Picture => {
            let not_one = || Failure::Failed(format!("{}: not a picture", request.input.display()));
            let found = from_picture(request, image.take().ok_or_else(not_one)?)?;
            notes.extend(found.notes);
            picture = Some(found.picture);
            detection = found.detection;
            (found.mask.recentred(center), found.from, None)
        }
    };

    let for_a_look = [
        (
            "--accept-low-confidence",
            request.land.accept_low_confidence,
        ),
        ("--ice", request.land.ice.is_some()),
    ];
    if let Some((option, _)) = for_a_look.iter().find(|(_, given)| *given)
        && detection.is_none()
    {
        return Err(Failure::Usage(format!(
            "{}: {option} is for a mask found by the look of a picture, and this one is from \
             {from}",
            request.input.display()
        )));
    }
    let picture = if !request.picture {
        None
    } else if netcdf_input {
        let (rgb, more) = grid_picture(request.input, &choices, land_variable)?;
        notes.extend(more);
        Some(rgb)
    } else {
        let mut rgb = picture.or_else(|| image.map(picture::to_rgb));
        if let Some(rgb) = &mut rgb {
            rgb.recentre(center);
        }
        rgb
    };
    Ok(Found {
        mask,
        from,
        notes,
        detection,
        picture,
        read,
    })
}
