//! What each variable of a file is: a grid that can be drawn, a coordinate, or
//! something else, and then why it cannot be drawn.

use std::collections::{HashMap, HashSet};

use netcdf_reader::{NcType, NcVariable};

use super::axes::{self, Axis, FoundBy, Kind};
use super::decode::{Decoder, is_numeric, text};
use super::file::{Dataset, MAX_CELLS, too_long, too_many_cells};
use crate::{Failure, Selection};

/// Why a variable cannot be drawn. When a whole file cannot, the first of these
/// that any variable has is the one to tell the user about.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Why {
    Rotated,
    Projected(String),
    Curvilinear,
    Unstructured,
    BadAxis(String),
    TooBig,
    Empty(String),
    UnknownAxes,
    Mesh,
    NoCoordinates,
    OneDimension,
    OtherDimensions,
    Text,
    UserType,
    Scalar,
}

const REGRID: &str = "Regrid it to a regular latitude-longitude grid first, for example with \
                      CDO:\ncdo remapbil,r720x360 in.nc out.nc";

impl Why {
    pub(super) fn reason(&self) -> String {
        match self {
            Self::Rotated => "rotated pole: its rows and columns are not latitudes and \
                              longitudes"
                .to_owned(),
            Self::Projected(units) if axes::is_length(units) && !units.contains('k') => {
                "projected coordinates in metres, not latitude and longitude".to_owned()
            }
            Self::Projected(_) => "projected coordinates, not latitude and longitude".to_owned(),
            Self::Curvilinear => {
                "curvilinear grid: latitude and longitude differ from cell to cell".to_owned()
            }
            Self::Unstructured => {
                "unstructured grid: points along one dimension, not rows and columns".to_owned()
            }
            Self::BadAxis(what) => what.clone(),
            Self::TooBig => format!("a grid of more than {MAX_CELLS} cells is too big to read"),
            Self::Empty(dimension) => format!("dimension {dimension} has no values"),
            Self::UnknownAxes => {
                "cannot tell which variables are latitude and longitude".to_owned()
            }
            Self::NoCoordinates => {
                "no coordinate variables, so where its cells are is unknown".to_owned()
            }
            Self::Mesh => {
                "only one dimension, as in a per-region mesh with no coordinates".to_owned()
            }
            Self::OneDimension => "only one dimension".to_owned(),
            Self::OtherDimensions => "not on the latitude and longitude dimensions".to_owned(),
            Self::Text => "text, not numbers".to_owned(),
            Self::UserType => "a user-defined type, not plain numbers".to_owned(),
            Self::Scalar => "a single value".to_owned(),
        }
    }

    /// What the user can do about it.
    pub(super) fn advice(&self) -> &'static str {
        match self {
            Self::Rotated | Self::Projected(_) | Self::Curvilinear | Self::Unstructured => REGRID,
            Self::UnknownAxes => "Name them with --lat-var and --lon-var.",
            Self::NoCoordinates => {
                "If variables hold its latitudes and longitudes, name them with --lat-var and \
                 --lon-var."
            }
            Self::Mesh => "Convert it to a latitude-longitude grid first.",
            _ => "",
        }
    }

    /// Whether it says something about the file, rather than that the variable
    /// was never a grid.
    pub(super) fn is_about_a_grid(&self) -> bool {
        *self <= Self::NoCoordinates
    }
}

/// Where a drawable variable's axes are.
#[derive(Clone, Debug)]
pub(super) struct Plan {
    pub(super) lat: Axis,
    pub(super) lon: Axis,
    /// Their places among the variable's dimensions.
    pub(super) lat_at: usize,
    pub(super) lon_at: usize,
}

#[derive(Debug)]
pub(super) enum Role {
    Grid(Box<Plan>),
    Coordinate,
    Not(Why),
}

pub(super) struct Survey<'a> {
    pub(super) variables: &'a [NcVariable],
    /// One for each variable.
    pub(super) roles: Vec<Role>,
}

impl Survey<'_> {
    pub(super) fn grids(&self) -> impl Iterator<Item = (usize, &Plan)> {
        self.roles.iter().enumerate().filter_map(|(i, r)| match r {
            Role::Grid(plan) => Some((i, plan.as_ref())),
            _ => None,
        })
    }

    /// Why nothing can be drawn, if that is so for a reason worth telling.
    pub(super) fn obstacle(&self) -> Option<&Why> {
        self.roles
            .iter()
            .filter_map(|r| match r {
                Role::Not(why) if why.is_about_a_grid() => Some(why),
                _ => None,
            })
            .min()
    }
}

fn dimension_names(var: &NcVariable) -> impl Iterator<Item = &str> {
    var.dimensions.iter().map(|d| d.name.as_str())
}

/// A variable over one dimension that is an axis, or could be named as one.
struct Candidate<'a> {
    var: &'a NcVariable,
    dimension: &'a str,
    kind: Option<(Kind, FoundBy)>,
}

impl Dataset {
    /// Sorts the variables into grids, coordinates and the rest.
    pub(super) fn survey(&self, selection: &Selection) -> Result<Survey<'_>, Failure> {
        let variables = self.variables()?;
        let ones: Vec<Candidate> = variables
            .iter()
            .filter_map(|var| {
                let [dimension] = var.dimensions.as_slice() else {
                    return None;
                };
                is_numeric(&var.dtype).then(|| Candidate {
                    var,
                    dimension: &dimension.name,
                    kind: axes::kind_of(var),
                })
            })
            .collect();
        for (option, name) in [
            ("--lat-var", &selection.lat_var),
            ("--lon-var", &selection.lon_var),
        ] {
            if let Some(name) = name
                && !ones.iter().any(|c| &c.var.name == name)
            {
                return Err(Failure::Usage(format!(
                    "{option} {name}: there is no one-dimensional variable of numbers by that name"
                )));
            }
        }

        let bounds: HashSet<String> = variables.iter().filter_map(|v| text(v, "bounds")).collect();
        let named = |name: &str| {
            [&selection.lat_var, &selection.lon_var]
                .iter()
                .any(|n| n.as_deref() == Some(name))
        };
        let mut search = Search {
            file: self,
            variables,
            selection,
            ones: &ones,
            values: HashMap::new(),
        };
        let mut roles = Vec::with_capacity(variables.len());
        for var in variables {
            let coordinate = match var.dimensions.as_slice() {
                [d] => d.name == var.name || axes::kind_of(var).is_some(),
                [_, _] => axes::kind_of_curved(var).is_some(),
                _ => false,
            };
            roles.push(
                if coordinate
                    || named(&var.name)
                    || bounds.contains(&var.name)
                    || var.attribute("grid_mapping_name").is_some()
                {
                    Role::Coordinate
                } else {
                    search.role(var)?
                },
            );
        }
        // Beside grids that can be drawn, a lone row of values is no sign of a
        // mesh.
        if roles.iter().any(|r| matches!(r, Role::Grid { .. })) {
            for role in &mut roles {
                if matches!(role, Role::Not(Why::Mesh)) {
                    *role = Role::Not(Why::OneDimension);
                }
            }
        }
        Ok(Survey { variables, roles })
    }
}

struct Search<'a, 'b> {
    file: &'a Dataset,
    variables: &'a [NcVariable],
    selection: &'a Selection,
    ones: &'b [Candidate<'a>],
    /// The values of the coordinate variables read so far.
    values: HashMap<&'a str, Vec<f64>>,
}

impl<'a, 'b> Search<'a, 'b> {
    fn role(&mut self, var: &'a NcVariable) -> Result<Role, Failure> {
        let not = |why| Ok(Role::Not(why));
        match var.dtype {
            NcType::Char | NcType::String => return not(Why::Text),
            ref t if !is_numeric(t) => return not(Why::UserType),
            _ if var.dimensions.is_empty() => return not(Why::Scalar),
            _ => {}
        }
        if self.is_rotated(var) {
            return not(Why::Rotated);
        }
        if let Some(units) = self.projected(var) {
            return not(Why::Projected(units));
        }
        let (lat, lon) = (
            self.axis_of(var, Kind::Lat, self.selection.lat_var.as_deref()),
            self.axis_of(var, Kind::Lon, self.selection.lon_var.as_deref()),
        );
        if let (Ok(Some(lat)), Ok(Some(lon))) = (&lat, &lon) {
            if lat.0.dimension == lon.0.dimension {
                return not(Why::Unstructured);
            }
            return self.plan(var, *lat, *lon);
        }
        if self.has_curved(var, Kind::Lat) && self.has_curved(var, Kind::Lon) {
            return not(Why::Curvilinear);
        }
        // A time or depth series has a coordinate, and values beside a table lie
        // on one of its dimensions. Values for the regions of a mesh, stored
        // without their positions, have neither.
        if let [only] = var.dimensions.as_slice() {
            let placed = self
                .ones
                .iter()
                .any(|c| c.dimension == only.name && (c.var.name == only.name || c.kind.is_some()));
            let beside = self.variables.iter().any(|v| {
                is_numeric(&v.dtype)
                    && v.dimensions.len() > 1
                    && dimension_names(v).any(|d| d == only.name)
            });
            return not(if placed || beside {
                Why::OneDimension
            } else {
                Why::Mesh
            });
        }
        let kinds: Vec<Kind> = self.ones.iter().filter_map(|c| Some(c.kind?.0)).collect();
        not(if lat.is_err() || lon.is_err() {
            Why::UnknownAxes
        } else if kinds.contains(&Kind::Lat) && kinds.contains(&Kind::Lon) {
            Why::OtherDimensions
        // Coordinates that could be latitude and longitude, if they were named.
        } else if dimension_names(var)
            .filter(|d| self.coordinate_of(d).is_some())
            .count()
            >= 2
        {
            Why::UnknownAxes
        } else {
            Why::NoCoordinates
        })
    }

    /// The axis of a kind on one of the variable's dimensions. `Err` if two
    /// dimensions have an equal claim.
    fn axis_of(
        &self,
        var: &NcVariable,
        kind: Kind,
        named: Option<&str>,
    ) -> Result<Option<(&'b Candidate<'a>, FoundBy)>, ()> {
        let mut found: Vec<(&'b Candidate<'a>, (FoundBy, bool))> = self
            .ones
            .iter()
            .filter(|c| dimension_names(var).any(|d| d == c.dimension))
            .filter_map(|c| {
                let by = match named {
                    Some(name) => (c.var.name == name).then_some(FoundBy::Override)?,
                    None => c.kind.filter(|&(k, _)| k == kind)?.1,
                };
                // A dimension's own coordinate before another on it.
                Some((c, (by, c.var.name != c.dimension)))
            })
            .collect();
        found.sort_by_key(|&(_, rank)| rank);
        match found.as_slice() {
            [] => Ok(None),
            [(first, a), (second, b), ..] if a == b && first.dimension != second.dimension => {
                Err(())
            }
            [(first, (by, _)), ..] => Ok(Some((first, *by))),
        }
    }

    fn plan(
        &mut self,
        var: &NcVariable,
        lat: (&Candidate<'a>, FoundBy),
        lon: (&Candidate<'a>, FoundBy),
    ) -> Result<Role, Failure> {
        let at = |dimension: &str| dimension_names(var).position(|d| d == dimension);
        let (Some(lat_at), Some(lon_at)) = (at(lat.0.dimension), at(lon.0.dimension)) else {
            return Ok(Role::Not(Why::OtherDimensions));
        };
        if let Some(empty) = var.dimensions.iter().find(|d| d.size == 0) {
            return Ok(Role::Not(Why::Empty(empty.name.clone())));
        }
        if too_many_cells(var.dimensions[lat_at].size, var.dimensions[lon_at].size) {
            return Ok(Role::Not(Why::TooBig));
        }
        let lat = match self.axis(lat, Kind::Lat)? {
            Ok(axis) => axis,
            Err(why) => return Ok(Role::Not(why)),
        };
        let lon = match self.axis(lon, Kind::Lon)? {
            Ok(axis) => axis,
            Err(why) => return Ok(Role::Not(why)),
        };
        Ok(Role::Grid(Box::new(Plan {
            lat,
            lon,
            lat_at,
            lon_at,
        })))
    }

    /// Reads a candidate's values and sees that they can be an axis.
    fn axis(
        &mut self,
        (from, found_by): (&Candidate<'a>, FoundBy),
        kind: Kind,
    ) -> Result<Result<Axis, Why>, Failure> {
        let name = &from.var.name;
        let bad = |what: &str| Ok(Err(Why::BadAxis(format!("coordinate {name} {what}"))));
        if too_long(from.var.dimensions[0].size) {
            return bad("is too long");
        }
        if !self.values.contains_key(name.as_str()) {
            let decoder = Decoder::new(from.var);
            let values = self
                .file
                .stored(name, &[None])?
                .into_iter()
                .map(|v| decoder.value(v).unwrap_or(f64::NAN))
                .collect();
            self.values.insert(name, values);
        }
        let values = &self.values[name.as_str()];
        // `x` and `y` with no units may only number the columns and rows.
        if found_by == FoundBy::Name
            && matches!(name.to_ascii_lowercase().as_str(), "x" | "y")
            && !matches!(from.var.dtype, NcType::Float | NcType::Double)
            && text(from.var, "units").is_none()
            && axes::are_indices(values)
        {
            return Ok(Err(Why::UnknownAxes));
        }
        match axes::check(values, kind) {
            Ok(()) => Ok(Ok(Axis {
                variable: name.clone(),
                dimension: from.dimension.to_owned(),
                found_by,
                values: values.clone(),
            })),
            Err(what) => bad(what),
        }
    }

    fn coordinate_of(&self, dimension: &str) -> Option<&Candidate<'a>> {
        self.ones
            .iter()
            .find(|c| c.dimension == dimension && c.var.name == dimension)
    }

    fn is_rotated(&self, var: &NcVariable) -> bool {
        let own = dimension_names(var).any(|d| {
            self.coordinate_of(d)
                .and_then(|c| text(c.var, "standard_name"))
                .is_some_and(|s| s.starts_with("grid_l"))
        });
        // `name` or `name: coordinate ...`.
        let mapping = text(var, "grid_mapping").unwrap_or_default();
        let mapping = mapping.split_whitespace().next().unwrap_or_default();
        own || self
            .variables
            .iter()
            .find(|v| v.name == mapping.trim_end_matches(':'))
            .and_then(|v| text(v, "grid_mapping_name"))
            .is_some_and(|m| m == "rotated_latitude_longitude")
    }

    /// The units of a map projection's coordinates, if the variable is on them
    /// and the user has not named the axes.
    fn projected(&self, var: &NcVariable) -> Option<String> {
        if self.selection.lat_var.is_some() || self.selection.lon_var.is_some() {
            return None;
        }
        dimension_names(var).find_map(|d| {
            let c = self.coordinate_of(d)?;
            let units = text(c.var, "units").unwrap_or_default();
            let standard = text(c.var, "standard_name").unwrap_or_default();
            let horizontal = matches!(text(c.var, "axis").as_deref(), Some("X" | "Y"))
                || matches!(c.var.name.to_ascii_lowercase().as_str(), "x" | "y");
            (standard.starts_with("projection_") || (horizontal && axes::is_length(&units)))
                .then_some(units)
        })
    }

    /// Whether a two-dimensional variable of this kind lies on the variable's
    /// dimensions.
    fn has_curved(&self, var: &NcVariable, kind: Kind) -> bool {
        self.variables.iter().any(|c| {
            c.dimensions.len() == 2
                && axes::kind_of_curved(c) == Some(kind)
                && dimension_names(c).all(|d| dimension_names(var).any(|own| own == d))
        })
    }
}
