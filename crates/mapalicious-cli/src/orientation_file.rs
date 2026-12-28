//! The orientation file: how the globe is turned, shared by the command line and
//! the web app.
//!
//! ```json
//! { "version": 1, "projection": "tetra-rect", "mesh": "n16-w0.5-smooth",
//!   "quaternion": [1.0, 0.0, 0.0, 0.0],
//!   "score": { "cut": 0.0, "shape_excess": 0.0, "misscaled": 0.0,
//!              "misscaled_patch": 0.0, "max_missized": 0.03,
//!              "missized_of": "land", "priority": "shapes" } }
//! ```
//!
//! `mesh` belongs to the tetrahedral rectangle alone, and so do the frame and
//! slide of one that is not in its classic frame:
//!
//! ```json
//! "frame": "wide", "slide": 0.3125
//! ```
//!
//! `frame` is `"classic"` or `"wide"`, and classic if it is left out. The wide
//! frame needs `slide`, at least 0 and less than 2, and the classic one takes
//! none. `misscaled` is the share of the land that is badly mis-sized, and
//! `misscaled_patch` that of the worst patch of the globe the size of South
//! America. `max_missized` is the most that the solver was let mis-size, a
//! share of what `missized_of` names: `"land"` as `misscaled`, or `"patch"` as
//! `misscaled_patch`. Files from before these were recorded do without, and
//! were limited by the land. `priority` is what came first among answers
//! within the limits, `"shapes"` or `"cuts"`, and was shapes where it is not
//! recorded. The score of the other
//! projections is `{ "cut": 0.0 }`, the share of their cut that is on land.
//!
//! The Dymaxion adds its net, without which the standard one is drawn:
//!
//! ```json
//! "net": { "tree_parent": [-1, 5, ...], "angle": 4.1887902 }
//! ```
//!
//! `tree_parent` names, for each of the icosahedron's 20 faces, the face it is
//! unfolded from, -1 for one of them, and `angle` turns the net on the page,
//! anticlockwise, in radians. Its score is `{ "cut": 0.0, "fill": 0.0 }`, with
//! `fill` the share of its bounding box that the net covers.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use mapalicious::{Cuts, DymaxionNet, Frame, Orientation, ProjectionKind, Slide, TetraRect};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::Failure;

const VERSION: u64 = 1;
/// The frames' names.
const CLASSIC: &str = "classic";
const WIDE: &str = "wide";
/// The tetrahedron's subdivision, area weight and smoothing, which the library
/// has built in.
const MESH: &str = "n16-w0.5-smooth";
/// The map before it was smoothed. An orientation chosen for it puts the world
/// somewhere slightly different on this one.
const UNSMOOTHED_MESH: &str = "n16-w0.5";
/// Far more than any orientation file needs, so that a wrong file is not read
/// whole into memory.
const MAX_BYTES: u64 = 1 << 20;

/// What an orientation file holds.
#[derive(Clone, Debug, PartialEq)]
pub struct OrientationFile {
    pub projection: ProjectionKind,
    pub orientation: Orientation,
    /// The tetrahedral rectangle's frame. No other projection has one.
    pub frame: Frame,
    /// How the Dymaxion is unfolded. No other projection has one.
    pub net: Option<DymaxionNet>,
    /// How good a solver found it. What is in it depends on the projection.
    pub score: Option<Map<String, Value>>,
}

/// The file as written.
#[derive(Serialize, Deserialize)]
struct Fields {
    version: u64,
    projection: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    mesh: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frame: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    slide: Option<f64>,
    quaternion: Vec<f64>,
    /// Read only for the Dymaxion: elsewhere it is one more field not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    net: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    score: Option<Map<String, Value>>,
}

/// A net as written.
#[derive(Serialize, Deserialize)]
struct Net {
    tree_parent: Vec<i64>,
    angle: f64,
}

fn read_net(net: Value) -> Result<DymaxionNet, String> {
    let fail = |why: &dyn std::fmt::Display| format!("\"net\": {why}");
    let net: Net = serde_json::from_value(net).map_err(|e| fail(&e))?;
    DymaxionNet::new(&net.tree_parent, net.angle).map_err(|e| fail(&e))
}

fn written(net: &DymaxionNet) -> Value {
    serde_json::to_value(Net {
        tree_parent: net.tree_parent().to_vec(),
        angle: net.angle(),
    })
    .expect("plain data")
}

/// The map a command is to draw or judge, as its options and orientation file
/// say.
pub(crate) struct Chosen {
    pub(crate) kind: ProjectionKind,
    /// `None` for the rest position, nothing having been said.
    pub(crate) orientation: Option<Orientation>,
    net: Option<DymaxionNet>,
    frame: Frame,
}

impl Chosen {
    /// The orientation file at `path`, if any, which has to agree with the
    /// projection `asked` for, and failing that the `quaternion` and `frame`.
    /// A frame that was asked for is refused with any projection but the
    /// tetrahedral rectangle.
    pub(crate) fn read(
        path: Option<&Path>,
        asked: Option<ProjectionKind>,
        quaternion: Option<Orientation>,
        frame: Option<Frame>,
    ) -> Result<Self, Failure> {
        let file = path
            .map(|path| OrientationFile::read_for(path, asked))
            .transpose()?;
        let kind = (file.as_ref().map(|file| file.projection))
            .or(asked)
            .unwrap_or(ProjectionKind::TetraRect);
        if frame.is_some() && kind != ProjectionKind::TetraRect {
            return Err(Failure::Usage(format!(
                "--frame is for tetra-rect; {} has no frames",
                kind.name()
            )));
        }
        Ok(Self {
            kind,
            net: file.as_ref().and_then(|file| file.net),
            frame: (file.as_ref().map(|file| file.frame))
                .or(frame)
                .unwrap_or_default(),
            orientation: file.map(|file| file.orientation).or(quaternion),
        })
    }

    pub(crate) fn map(&self) -> Box<dyn Cuts> {
        if self.kind == ProjectionKind::TetraRect {
            return Box::new(TetraRect::new().with_frame(self.frame));
        }
        self.kind.build_with(self.net.as_ref())
    }

    /// What should be said of a choice that is not all there.
    pub(crate) fn note(&self) -> Option<&'static str> {
        (self.kind == ProjectionKind::Dymaxion && self.net.is_none()).then_some(
            "dymaxion: no net is given, so the standard one is drawn; solve writes the net \
             that suits a world",
        )
    }
}

impl OrientationFile {
    /// Reads the text of a file. Fields it does not know are ignored.
    ///
    /// # Errors
    ///
    /// A sentence saying what is wrong with the text.
    pub fn parse(text: &[u8]) -> Result<Self, String> {
        // Some editors start a file with a byte order mark.
        let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
        let value: Value = serde_json::from_slice(text).map_err(|e| format!("not JSON: {e}"))?;
        // The version comes first: another one may lay everything out afresh.
        match value.get("version") {
            None => return Err("not an orientation file: it has no \"version\"".to_owned()),
            Some(v) if v.as_u64() != Some(VERSION) => {
                return Err(format!(
                    "version {v} is not supported, only version {VERSION}"
                ));
            }
            Some(_) => {}
        }
        let fields: Fields =
            serde_json::from_value(value).map_err(|e| format!("not an orientation file: {e}"))?;
        let Some(projection) = ProjectionKind::from_name(&fields.projection) else {
            return Err(format!(
                "projection {:?} is not supported, only {}",
                fields.projection,
                ProjectionKind::ALL.map(ProjectionKind::name).join(", ")
            ));
        };
        let frame = if projection == ProjectionKind::TetraRect {
            check_mesh(fields.mesh.as_deref())?;
            read_frame(fields.frame.as_deref(), fields.slide)?
        } else {
            Frame::Classic
        };
        let &[w, x, y, z] = fields.quaternion.as_slice() else {
            return Err(format!(
                "the quaternion must be four numbers, w x y z, not {}",
                fields.quaternion.len()
            ));
        };
        let orientation = Orientation::new(w, x, y, z)
            .ok_or_else(|| "the quaternion is all zeros, which is no rotation".to_owned())?;
        let net = (fields.net)
            .filter(|_| projection == ProjectionKind::Dymaxion)
            .map(read_net)
            .transpose()?;
        Ok(Self {
            projection,
            orientation,
            frame,
            net,
            score: fields.score,
        })
    }

    /// Reads a file that has to agree with the projection asked for, if one
    /// was.
    ///
    /// # Errors
    ///
    /// A [`Failure`] naming the file.
    pub fn read_for(path: &Path, asked: Option<ProjectionKind>) -> Result<Self, Failure> {
        let file = Self::read(path)?;
        match asked {
            Some(asked) if asked != file.projection => Err(Failure::Usage(format!(
                "{}: the file is for {}, not {}; leave out --projection, or give the file \
                 that goes with it",
                path.display(),
                file.projection.name(),
                asked.name()
            ))),
            _ => Ok(file),
        }
    }

    /// Reads a file.
    ///
    /// # Errors
    ///
    /// A [`Failure`] naming the file.
    pub fn read(path: &Path) -> Result<Self, Failure> {
        let fail = |why: String| Failure::Failed(format!("{}: {why}", path.display()));
        let mut text = Vec::new();
        File::open(path)
            .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut text))
            .map_err(|e| fail(format!("cannot read the orientation file: {e}")))?;
        if text.len() as u64 > MAX_BYTES {
            return Err(fail("too big to be an orientation file".to_owned()));
        }
        Self::parse(&text).map_err(fail)
    }

    /// The file's text, ending in a newline.
    ///
    /// # Panics
    ///
    /// Never: every field can be written as JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let slide = match self.frame {
            Frame::Wide(slide) if self.projection == ProjectionKind::TetraRect => Some(slide.get()),
            _ => None,
        };
        let fields = Fields {
            version: VERSION,
            projection: self.projection.name().to_owned(),
            mesh: (self.projection == ProjectionKind::TetraRect).then(|| MESH.to_owned()),
            frame: slide.map(|_| WIDE.to_owned()),
            slide,
            quaternion: self.orientation.quaternion().to_vec(),
            net: (self.net.as_ref())
                .filter(|_| self.projection == ProjectionKind::Dymaxion)
                .map(written),
            score: self.score.clone(),
        };
        let mut text = serde_json::to_string_pretty(&fields).expect("plain data");
        text.push('\n');
        text
    }
}

/// The frame that `frame` and `slide` name.
fn read_frame(frame: Option<&str>, slide: Option<f64>) -> Result<Frame, String> {
    match (frame, slide) {
        (None | Some(CLASSIC), None) => Ok(Frame::Classic),
        (None | Some(CLASSIC), Some(_)) => {
            Err("a slide is for the wide frame, not the classic one".to_owned())
        }
        (Some(WIDE), None) => Err("not an orientation file: missing field `slide`".to_owned()),
        (Some(WIDE), Some(slide)) => Slide::new(slide)
            .map(Frame::Wide)
            .ok_or_else(|| format!("the slide must be at least 0 and less than 2, not {slide}")),
        (Some(frame), _) => Err(format!(
            "frame {frame:?} is not supported, only {CLASSIC:?} and {WIDE:?}"
        )),
    }
}

fn check_mesh(mesh: Option<&str>) -> Result<(), String> {
    match mesh {
        None => Err("not an orientation file: missing field `mesh`".to_owned()),
        Some(UNSMOOTHED_MESH) => Err(format!(
            "mesh {UNSMOOTHED_MESH:?} is the map as it was before it was smoothed: \
             solve again to get an orientation for {MESH:?}"
        )),
        Some(MESH) => Ok(()),
        Some(mesh) => Err(format!("mesh {mesh:?} is not supported, only {MESH:?}")),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const GOOD: &str = r#"{"version": 1, "projection": "tetra-rect", "mesh": "n16-w0.5-smooth",
        "quaternion": [0.5, -0.5, 0.5, -0.5]}"#;

    fn bits(file: &OrientationFile) -> [u64; 4] {
        file.orientation.quaternion().map(f64::to_bits)
    }

    #[test]
    fn a_file_is_read() {
        let file = OrientationFile::parse(GOOD.as_bytes()).unwrap();
        assert_eq!(bits(&file), [0.5, -0.5, 0.5, -0.5].map(f64::to_bits));
        assert_eq!(file.score, None);
    }

    #[test]
    fn extras_a_score_and_a_byte_order_mark_are_accepted() {
        let text = format!(
            "\u{feff}{}",
            GOOD.replace('}', r#", "note": [1], "score": {"cut": 0.25}}"#)
        );
        let file = OrientationFile::parse(text.as_bytes()).unwrap();
        assert_eq!(file.score.unwrap()["cut"], 0.25);
    }

    /// Only the tetrahedral rectangle has a mesh.
    #[test]
    fn the_other_projections_need_no_mesh() {
        for kind in ProjectionKind::ALL {
            let file = OrientationFile {
                projection: kind,
                orientation: Orientation::IDENTITY,
                frame: Frame::Classic,
                net: None,
                score: None,
            };
            let text = file.to_json();
            let tetra = kind == ProjectionKind::TetraRect;
            assert_eq!(text.contains("\"mesh\""), tetra, "{text}");
            assert_eq!(OrientationFile::parse(text.as_bytes()), Ok(file));
        }
        let text = GOOD.replace("tetra-rect", "lambert");
        let got = OrientationFile::parse(text.as_bytes()).unwrap();
        assert_eq!(got.projection, ProjectionKind::Lambert);
        let text = GOOD.replace("tetra-rect", "mollweide");
        let got = OrientationFile::parse(text.as_bytes()).unwrap_err();
        assert!(
            got.contains("only tetra-rect, equal-earth, lambert,"),
            "{got}"
        );
    }

    #[test]
    fn a_quaternion_off_unit_length_is_normalised() {
        let text = GOOD.replace("[0.5, -0.5, 0.5, -0.5]", "[2.0, -2.0, 2.0, -2.0]");
        let file = OrientationFile::parse(text.as_bytes()).unwrap();
        assert_eq!(bits(&file), [0.5, -0.5, 0.5, -0.5].map(f64::to_bits));
    }

    #[test]
    fn what_is_wrong_is_said() {
        for (from, to, want) in [
            (
                "\"version\": 1",
                "\"version\": 2",
                "version 2 is not supported",
            ),
            ("\"version\": 1", "\"version\": \"1\"", "version \"1\""),
            ("\"version\": 1,", "", "no \"version\""),
            ("tetra-rect", "mollweide", "projection \"mollweide\""),
            (
                "n16-w0.5-smooth",
                "n8-w0.5",
                "mesh \"n8-w0.5\" is not supported",
            ),
            ("n16-w0.5-smooth", "n16-w0.5", "solve again"),
            (", -0.5]", "]", "not 3"),
            ("-0.5]", "-0.5, 1]", "not 5"),
            ("[0.5, -0.5, 0.5, -0.5]", "[0, 0, 0, 0]", "all zeros"),
            ("[0.5, -0.5, 0.5, -0.5]", "[1e999, 0, 0, 0]", "not JSON"),
            ("\"mesh\": \"n16-w0.5-smooth\",", "", "missing field `mesh`"),
            ("-0.5]", "-0.5], \"score\": 3", "not an orientation file"),
            ("{", "", "not JSON"),
        ] {
            let text = GOOD.replacen(from, to, 1);
            assert_ne!(text, GOOD, "{from}");
            let got = OrientationFile::parse(text.as_bytes()).unwrap_err();
            assert!(got.contains(want), "{to}: {got}");
        }
    }

    fn dymaxion(net: &str) -> Result<OrientationFile, String> {
        let text = format!(
            r#"{{"version": 1, "projection": "dymaxion", "quaternion": [1, 0, 0, 0]{net}}}"#
        );
        OrientationFile::parse(text.as_bytes())
    }

    #[test]
    fn a_dymaxion_has_its_net_written_and_read() {
        let tree = DymaxionNet::standard().tree_parent();
        let net = DymaxionNet::new(&tree, 1.25).unwrap();
        let file = OrientationFile {
            projection: ProjectionKind::Dymaxion,
            orientation: Orientation::IDENTITY,
            frame: Frame::Classic,
            net: Some(net),
            score: None,
        };
        let text = file.to_json();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            value["net"],
            serde_json::json!({"tree_parent": tree.to_vec(), "angle": 1.25})
        );
        assert_eq!(OrientationFile::parse(text.as_bytes()), Ok(file.clone()));
        // Without one there is none, and no other projection writes or reads it.
        assert_eq!(dymaxion("").unwrap().net, None);
        let other = OrientationFile {
            projection: ProjectionKind::Butterfly,
            ..file
        };
        assert!(!other.to_json().contains("\"net\""));
        let text = GOOD.replace('}', r#", "net": 3}"#);
        assert_eq!(OrientationFile::parse(text.as_bytes()).unwrap().net, None);
    }

    #[test]
    fn a_bad_net_is_refused_and_said_why() {
        let good = DymaxionNet::standard().tree_parent().to_vec();
        let with = |at: usize, parent: i64| {
            let mut tree = good.clone();
            tree[at] = parent;
            format!(r#", "net": {{"tree_parent": {tree:?}, "angle": 0}}"#)
        };
        for (net, want) in [
            (r#", "net": 3"#.to_owned(), "invalid type"),
            (r#", "net": {"angle": 0}"#.to_owned(), "tree_parent"),
            (
                r#", "net": {"tree_parent": [-1], "angle": 0}"#.to_owned(),
                "20 entries, one a face, not 1",
            ),
            (
                format!(r#", "net": {{"tree_parent": {good:?}}}"#),
                "missing field `angle`",
            ),
            (
                format!(r#", "net": {{"tree_parent": {good:?}, "angle": null}}"#),
                "invalid type: null",
            ),
            (with(1, 20), "face 1 has the parent 20"),
            (with(1, -2), "face 1 has the parent -2"),
            (with(1, -1), "exactly one -1, the root, not 2"),
            (with(1, 18), "share no side"),
            (with(0, 5), "not 0"),
            (with(5, 10), "never reach the root"),
        ] {
            let got = dymaxion(&net).unwrap_err();
            assert!(got.starts_with("\"net\": "), "{got}");
            assert!(got.contains(want), "{net}: {got}");
        }
    }

    /// The web viewer reads the same files with its own parser. Both are held to
    /// one list of what to take and what to refuse.
    #[test]
    fn the_web_viewers_cases_are_read_the_same_way() {
        let cases = include_str!("../../../web/tests/orientation-cases.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();
        assert!(cases.len() >= 20);
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let got = OrientationFile::parse(case["text"].as_str().unwrap().as_bytes());
            match (got, case["error"].as_str()) {
                (Ok(file), None) => {
                    let want = case["quaternion"].as_array().unwrap();
                    for (got, want) in file.orientation.quaternion().into_iter().zip(want) {
                        let off = got - want.as_f64().unwrap();
                        assert!(off.abs() < 1e-15, "{name}: {off}");
                    }
                    let projection = case["projection"].as_str().unwrap_or("tetra-rect");
                    assert_eq!(file.projection.name(), projection, "{name}");
                    let net = file.net.as_ref().map(written);
                    assert_eq!(net.as_ref(), case.get("net"), "{name}");
                    let slide = match file.frame {
                        Frame::Classic => None,
                        Frame::Wide(slide) => Some(slide.get()),
                    };
                    assert_eq!(slide, case["slide"].as_f64(), "{name}");
                }
                (Err(got), Some(want)) => assert!(got.contains(want), "{name}: {got}"),
                (got, _) => panic!("{name}: {got:?}"),
            }
        }
    }

    /// The names the viewer checks a file against come from here. To write them:
    /// `MAPALICIOUS_WRITE_WEB=1 cargo test -p mapalicious-cli web`.
    #[test]
    fn the_web_viewers_format_is_up_to_date() {
        let names = ProjectionKind::ALL
            .map(|kind| format!("{:?}", kind.name()))
            .join(", ");
        let want = format!(
            "// Written by crates/mapalicious-cli/src/orientation_file.rs. Do not edit.\n\
             export const VERSION = {VERSION};\n\
             export const PROJECTIONS = [{names}];\n\
             export const MESH = {MESH:?};\n\
             export const UNSMOOTHED_MESH = {UNSMOOTHED_MESH:?};\n"
        );
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/projections/format.js");
        if std::env::var_os("MAPALICIOUS_WRITE_WEB").is_some() {
            std::fs::write(&path, &want).unwrap();
        }
        let got = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            got.replace("\r\n", "\n"),
            want,
            "web/projections/format.js is out of date: run MAPALICIOUS_WRITE_WEB=1 cargo test -p mapalicious-cli web"
        );
    }

    /// A wide map's file says so, and a classic one's is as it always was.
    #[test]
    fn a_wide_frame_is_written_with_its_slide() {
        let file = OrientationFile {
            projection: ProjectionKind::TetraRect,
            orientation: Orientation::IDENTITY,
            frame: Frame::Wide(Slide::new(0.3125).unwrap()),
            net: None,
            score: None,
        };
        let written: Value = serde_json::from_str(&file.to_json()).unwrap();
        let want = serde_json::json!({
            "version": 1, "projection": "tetra-rect", "mesh": "n16-w0.5-smooth",
            "frame": "wide", "slide": 0.3125, "quaternion": [1.0, 0.0, 0.0, 0.0]
        });
        assert_eq!(written, want);
        assert_eq!(
            OrientationFile::parse(file.to_json().as_bytes()),
            Ok(file.clone())
        );
        // No other projection has a frame to write.
        let other = OrientationFile {
            projection: ProjectionKind::Lambert,
            ..file
        };
        let text = other.to_json();
        assert!(!text.contains("frame") && !text.contains("slide"), "{text}");
    }

    #[test]
    fn what_is_written_is_the_documented_layout() {
        let file = OrientationFile {
            projection: ProjectionKind::TetraRect,
            orientation: Orientation::IDENTITY,
            frame: Frame::Classic,
            net: None,
            score: None,
        };
        let written: Value = serde_json::from_str(&file.to_json()).unwrap();
        let want = serde_json::json!({
            "version": 1, "projection": "tetra-rect", "mesh": "n16-w0.5-smooth",
            "quaternion": [1.0, 0.0, 0.0, 0.0]
        });
        assert_eq!(written, want);
        assert!(file.to_json().ends_with("}\n"));
    }

    #[test]
    fn only_a_file_of_sensible_size_is_read() {
        let path = std::env::temp_dir().join(format!("mapalicious-{}.json", std::process::id()));
        // One mebibyte is allowed, and not a byte more.
        for (length, ok) in [(1 << 20, true), ((1 << 20) + 1, false)] {
            let mut text = GOOD.as_bytes().to_vec();
            text.resize(length, b' ');
            std::fs::write(&path, &text).unwrap();
            let got = OrientationFile::read(&path);
            assert_eq!(got.is_ok(), ok, "{length}: {got:?}");
            if let Err(e) = got {
                assert!(e.to_string().contains("too big"), "{e}");
            }
        }
        std::fs::remove_file(path).unwrap();
    }

    proptest! {
        #[test]
        fn any_bytes_are_read_or_refused(bytes in proptest::collection::vec(any::<u8>(), 0..200)) {
            let _ = OrientationFile::parse(&bytes);
        }

        #[test]
        fn a_damaged_file_is_read_or_refused(at in 0..GOOD.len(), byte in any::<u8>()) {
            let mut text = GOOD.as_bytes().to_vec();
            text[at] = byte;
            let _ = OrientationFile::parse(&text);
        }

        #[test]
        fn what_is_written_reads_back(
            q in proptest::array::uniform4(-1.0_f64..1.0),
            slide in proptest::option::of(0.0_f64..2.0),
        ) {
            prop_assume!(q.iter().any(|c| c.abs() > 1e-3));
            let mut score = Map::new();
            score.insert("cut".to_owned(), q[0].into());
            let file = OrientationFile {
                projection: ProjectionKind::TetraRect,
                orientation: Orientation::new(q[0], q[1], q[2], q[3]).unwrap(),
                frame: slide.map_or(Frame::Classic, |s| Frame::Wide(Slide::new(s).unwrap())),
                net: None,
                score: Some(score),
            };
            let got = OrientationFile::parse(file.to_json().as_bytes()).unwrap();
            prop_assert_eq!(got.frame, file.frame);
            prop_assert_eq!(&got.score, &file.score);
            // Reading normalises again, which may move the last bit.
            let pairs = got.orientation.quaternion().into_iter().zip(file.orientation.quaternion());
            for (a, b) in pairs {
                prop_assert!((a - b).abs() <= 2.0 * f64::EPSILON);
            }
        }
    }
}
