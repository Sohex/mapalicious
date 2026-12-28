//! `mapalicious measure`.

use std::fmt::Write as _;
use std::io::Write;

use mapalicious::{Measures, Orientation, ProjectionKind, Survey};
use serde_json::{Map, Value};

use crate::Failure;
use crate::args::MeasureArgs;
use crate::mask::{Refused, account, refusal, say};
use crate::orientation_file::OrientationFile;
use crate::source::{self, Request};

/// The six, as they are named in the table and in JSON, and what each is.
const NAMES: [(&str, &str); 6] = [
    ("isotropy", "shapes stretched more one way than the other"),
    ("area", "sizes drawn to different scales"),
    ("flexion", "straight routes (great circles) bent on the map"),
    ("skewness", "routes stretched unevenly along their length"),
    ("distance", "distances drawn to different scales"),
    ("cuts", "how often the map's cuts come between places"),
];

/// The width of a column of the table, and of the names of its rows.
const COLUMN: usize = 10;
const ROW: usize = 12;

pub(crate) fn run(
    args: &MeasureArgs,
    out: &mut dyn Write,
    log: &mut dyn Write,
) -> Result<(), Failure> {
    let file = (args.orientation.as_deref())
        .map(|path| OrientationFile::read_for(path, args.projection))
        .transpose()?;
    let kind = (file.as_ref().map(|file| file.projection))
        .or(args.projection)
        .unwrap_or(ProjectionKind::TetraRect);
    let orientation = file.map(|file| file.orientation).or(args.quaternion);
    let found = match &args.input {
        None => None,
        Some(input) => {
            let found = source::find(&Request {
                input,
                land: &args.land,
                netcdf: &args.netcdf,
                center_lon: args.center_lon,
                picture: false,
            })?;
            let (mut notes, refused) = account(&found, args.land.accept_low_confidence);
            if orientation.is_none() {
                notes.push(
                    "no --orientation or --quaternion, so the globe is in its rest position"
                        .to_owned(),
                );
            }
            say(log, notes);
            if let Some(Refused(doubt)) = refused {
                return Err(Failure::Failed(refusal(
                    input,
                    None,
                    doubt,
                    "nothing is measured",
                )));
            }
            Some(found)
        }
    };

    let survey = Survey::new(kind.build().as_ref());
    let globe = survey.globe();
    let orientation = orientation.unwrap_or(Orientation::IDENTITY);
    let land = match (&found, &args.input) {
        (Some(found), Some(input)) => {
            let measured = survey.land(&found.mask, &[orientation]).pop().flatten();
            let none =
                || Failure::Failed(format!("{}: too little land to measure", input.display()));
            Some(measured.ok_or_else(none)?)
        }
        _ => None,
    };

    let text = if args.json {
        json(kind, &globe, land.as_ref().map(|land| (land, orientation)))
    } else {
        table(&globe, land.as_ref())
    };
    out.write_all(text.as_bytes())
        .map_err(|e| Failure::Failed(format!("cannot write the measures: {e}")))
}

fn table(globe: &Measures, land: Option<&Measures>) -> String {
    let row = |name: &str, cells: [String; 6]| {
        let mut row = format!("{name:ROW$}");
        for cell in cells {
            let _ = write!(row, "{cell:>COLUMN$}");
        }
        row.push('\n');
        row
    };
    let numbers = |m: &Measures| m.values().map(|v| format!("{v:.3}"));
    let mut text = row("", NAMES.map(|(name, _)| name.to_owned()));
    text += &row("whole globe", numbers(globe));
    if let Some(land) = land {
        text += &row("land only", numbers(land));
    }
    text += "\nLess is better in all six, and 0 is true to the globe:\n";
    for (name, meaning) in NAMES {
        // Writing to a string cannot fail.
        let _ = writeln!(text, "  {name:COLUMN$}{meaning}");
    }
    let _ = write!(
        text,
        "\nWhole globe: the projection's own, however the globe is turned under it. The six \
         added up\nas Goldberg and Gott weigh them come to {:.3}; the equirectangular map's \
         published ones, to 6.\n",
        globe.sum()
    );
    if land.is_some() {
        text += "Land only: the same over the land, for this orientation. Its cuts are lower \
                 than the whole\nglobe's if the cuts keep off the land more often than not.\n";
    }
    text
}

fn object(measures: &Measures) -> Map<String, Value> {
    let each = NAMES.iter().zip(measures.values());
    each.map(|(&(name, _), value)| (name.to_owned(), value.into()))
        .collect()
}

fn json(kind: ProjectionKind, globe: &Measures, land: Option<(&Measures, Orientation)>) -> String {
    let mut whole = object(globe);
    whole.insert("sum".to_owned(), globe.sum().into());
    let mut all = Map::new();
    all.insert("projection".to_owned(), kind.name().into());
    all.insert("globe".to_owned(), whole.into());
    if let Some((land, orientation)) = land {
        all.insert(
            "quaternion".to_owned(),
            orientation.quaternion().to_vec().into(),
        );
        all.insert("land".to_owned(), object(land).into());
    }
    let mut text = serde_json::to_string_pretty(&all).expect("plain data");
    text.push('\n');
    text
}
