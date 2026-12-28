//! What the viewer gets for the projections besides the tetrahedral rectangle:
//! `web/projections/generated.js` and `generated.wgsl`, the picker's options in
//! `web/index.html`, `web/tests/nets.json`, which holds the page's unfolding of
//! the Dymaxion to the library's, and `web/tests/frames.json`, which holds its
//! drawing of the tetrahedral rectangle's wide frame to the library's.

use std::f64::consts::TAU;
use std::fmt::Write as _;

use super::{HEADER, list, vec3, web};
use crate::projections::dymaxion::{FACES, shared, side, vertices};
use crate::projections::equal_earth::{self, A};
use crate::projections::lambert::{MIDDLE, RADIUS};
use crate::projections::net::PAD;
use crate::projections::winkel::{BEYOND, COS_STANDARD};
use crate::render::lines::{CLEARANCE, OUTLINE, OUTLINE_ALPHA};
use crate::tetra::{ROW, WIDE};
use crate::{
    DymaxionNet, Extent, Frame, Lambert, MOST_FACES, PolyhedralNet, Projection, ProjectionKind,
    Slide, TetraRect,
};

/// The Newton steps the shader takes for Winkel tripel, enough in 32 bits.
const WINKEL_STEPS: u32 = 4;
/// How far below zero a barycentric weight may be in the shader and the point
/// still be on the map: [`PolyhedralNet`]'s edge, for 32 bits.
const NET_EDGE: f64 = 2e-6;

fn numbers(v: &[f64]) -> String {
    format!("[{}]", list(v))
}

fn rows<const N: usize>(v: &[[f64; N]]) -> String {
    format!("[{}]", list(v.iter().map(|row| numbers(row))))
}

fn boxed(e: Extent) -> String {
    numbers(&[e.x_min, e.y_min, e.x_max - e.x_min, e.y_max - e.y_min])
}

/// A net's faces and the sides where the map stops, as `net.js` takes them.
fn net(map: &PolyhedralNet) -> String {
    let faces = list(map.faces().iter().map(|f| {
        format!(
            "{{\"origin\": {}, \"rows\": {}, \"sphere\": {}}}",
            numbers(&f.origin),
            rows(&f.rows),
            rows(&f.sphere)
        )
    }));
    let cuts = list(
        crate::Cuts::seams(map)
            .iter()
            .filter(|s| !s.folded)
            .map(|s| {
                let [a, b] = s.ends;
                numbers(&[a.0, a.1, b.0, b.1])
            }),
    );
    format!(
        "\"faces\": [{faces}], \"cuts\": [{cuts}], \"box\": {}",
        boxed(map.extent())
    )
}

fn script() -> String {
    let extents = list(
        ProjectionKind::ALL
            .into_iter()
            .filter(|&k| k != ProjectionKind::Dymaxion)
            .map(|k| format!("\"{}\": {}", k.name(), boxed(k.build().extent()))),
    );
    let faces = list(FACES.map(|f| format!("[{}]", list(f))));
    let side = side();
    let root = rows(&[
        [0.0, 0.0],
        [side, 0.0],
        [side / 2.0, side * 3.0_f64.sqrt() / 2.0],
    ]);
    let standard = DymaxionNet::standard();
    format!(
        "{HEADER}// Each map's box: left, bottom, width and height.\n\
         export const BOXES = {{{extents}}};\n\
         export const BUTTERFLY = {{{}}};\n\
         // The icosahedron, the corners of the face a net starts at, and the net drawn\n\
         // when a file gives none.\n\
         export const VERTICES = {};\n\
         export const FACES = [{faces}];\n\
         export const ROOT = {root};\n\
         export const PAD = {PAD};\n\
         export const STANDARD = {{\"tree_parent\": [{}], \"angle\": {}}};\n",
        net(&PolyhedralNet::butterfly()),
        rows(&vertices()),
        list(standard.tree_parent()),
        standard.angle()
    )
}

/// The matrix whose columns are where a disc's right, up and middle point.
fn frames(lambert: Lambert) -> String {
    let matrices = lambert
        .frames
        .map(|frame| format!("mat3x3f({})", list(frame.map(vec3))));
    format!("array<mat3x3f, 2>({})", list(matrices))
}

fn shader() -> String {
    let top = ProjectionKind::EqualEarth.build().extent().y_max;
    let coefficients = list(A.map(|c| format!("{c:?}")));
    let mut text = HEADER.to_owned();
    let mut constant = |name: &str, kind: &str, value: String| {
        let _ = writeln!(text, "const {name}: {kind} = {value};");
    };
    constant("EE_A", "vec4f", format!("vec4f({coefficients})"));
    constant("EE_M", "f32", format!("{:?}", equal_earth::M));
    constant("EE_STEPS", "u32", format!("{}u", equal_earth::STEPS));
    constant("EE_TOP", "f32", format!("{top:?}"));
    constant("LAMBERT_RADIUS", "f32", format!("{RADIUS:?}"));
    constant("LAMBERT_MIDDLE", "f32", format!("{MIDDLE:?}"));
    constant(
        "LAMBERT",
        "array<mat3x3f, 2>",
        frames(Lambert::equatorial()),
    );
    constant(
        "LAMBERT_POLAR",
        "array<mat3x3f, 2>",
        frames(Lambert::polar()),
    );
    constant("WINKEL_COS", "f32", format!("{COS_STANDARD:?}"));
    constant("WINKEL_BEYOND", "f32", format!("{BEYOND:?}"));
    constant("WINKEL_STEPS", "u32", format!("{WINKEL_STEPS}u"));
    constant("MOST_FACES", "u32", format!("{MOST_FACES}u"));
    // A side that is no cut is shared by two triangles.
    constant("MOST_CUTS", "u32", format!("{}u", most_cuts()));
    constant("NET_EDGE", "f32", format!("{NET_EDGE:?}"));
    constant("OUTLINE", "vec3f", vec3(OUTLINE));
    constant("OUTLINE_ALPHA", "f32", format!("{OUTLINE_ALPHA:?}"));
    constant("CLEARANCE", "f32", format!("{CLEARANCE}.0"));
    text
}

/// The sides a net of [`MOST_FACES`] triangles stops at: all of them but two
/// for each of the joins that make it one piece.
fn most_cuts() -> usize {
    3 * MOST_FACES - 2 * (MOST_FACES - 1)
}

/// A tree over the faces grown in a haphazard order that `seed` settles.
fn tree(mut seed: u64) -> [i64; 20] {
    let mut next = |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        usize::try_from((seed >> 33) % below as u64).expect("small")
    };
    let mut parents = [-1; 20];
    let mut grown = vec![next(20)];
    while grown.len() < 20 {
        let reach: Vec<(usize, usize)> = grown
            .iter()
            .flat_map(|&p| (0..20).map(move |f| (f, p)))
            .filter(|&(f, p)| !grown.contains(&f) && shared(f, p).is_some())
            .collect();
        let (face, parent) = reach[next(reach.len())];
        parents[face] = i64::try_from(parent).expect("a face");
        grown.push(face);
    }
    parents
}

/// Points on and beside every side of every face of a net, with what the map
/// shows there, `null` off the map.
fn beside_sides(map: &PolyhedralNet) -> String {
    let mut points = Vec::new();
    for seam in crate::Cuts::seams(map) {
        let [(ax, ay), (bx, by)] = seam.ends;
        let length = (bx - ax).hypot(by - ay);
        for along in [0.02, 0.5, 0.97] {
            for off in [-1e-3, -1e-5, 0.0, 1e-5, 1e-3] {
                let x = ax + along * (bx - ax) - off * (by - ay) / length;
                let y = ay + along * (by - ay) + off * (bx - ax) / length;
                let shown = map
                    .inverse(x, y)
                    .map_or_else(|| "null".to_owned(), |v| numbers(&v));
                points.push(format!("[{x}, {y}, {off}, {shown}]"));
            }
        }
    }
    format!("[{}]", list(points))
}

/// The standard net, the same turned far round the other way, two haphazard
/// ones, and the butterfly.
fn nets() -> String {
    let standard = DymaxionNet::standard();
    let chosen = [
        (standard.tree_parent(), standard.angle()),
        (standard.tree_parent(), -7.5),
        (tree(1), 0.3),
        (tree(2), 2.5 * TAU),
    ];
    let mut entries: Vec<String> = chosen
        .iter()
        .map(|(parents, angle)| {
            let map = DymaxionNet::new(parents, *angle).expect("a net").map();
            format!(
                "{{\"name\": \"dymaxion\", \"tree_parent\": [{}], \"angle\": {angle}, {},\n \
                 \"points\": {}}}",
                list(parents),
                net(&map),
                beside_sides(&map)
            )
        })
        .collect();
    let butterfly = PolyhedralNet::butterfly();
    entries.push(format!(
        "{{\"name\": \"butterfly\", {},\n \"points\": {}}}",
        net(&butterfly),
        beside_sides(&butterfly)
    ));
    format!("[\n{}\n]\n", entries.join(",\n"))
}

/// What the wide frame shows at a few slides: at its corners, the middles of
/// its sides, and places haphazard over it and round it.
fn slid() -> String {
    let map = TetraRect::new();
    let (width, height) = (WIDE, ROW);
    let entries = [0.0, 0.3125, 1.0, 1.7, 1.996_093_75].map(|at| {
        let slide = Slide::new(at).expect("a slide");
        let map = map.clone().with_frame(Frame::Wide(slide));
        let corners = [0.0, 0.5, 1.0]
            .into_iter()
            .flat_map(|x| [0.0, 0.5, 1.0].map(|y| [x * width, y * height]));
        let inside = (0..120_u32).map(|i| {
            let [x, y] = [0.754_877_666, 0.569_840_296].map(|by| (f64::from(i) * by).fract());
            [x * width, y * height]
        });
        let points = list(corners.chain(inside).map(|[x, y]| {
            let v = map.inverse(x, y).expect("inside");
            numbers(&[x, y, v[0], v[1], v[2]])
        }));
        format!("{{\"slide\": {at}, \"points\": [{points}]}}")
    });
    format!("[\n{}\n]\n", entries.join(",\n"))
}

/// The picker's options, one a projection.
fn options() -> String {
    ProjectionKind::ALL
        .into_iter()
        .fold(String::new(), |mut out, k| {
            let _ = writeln!(out, "      <option value={}>{}", k.name(), k.title());
            out
        })
}

/// A text apart from its numbers, and the numbers. They come through the
/// platform's maths library, whose last digit may differ.
fn split(text: &str) -> (String, Vec<f64>) {
    let (mut rest, mut numbers, mut digits) = (String::new(), Vec::new(), String::new());
    let mut take = |digits: &mut String, rest: &mut String| {
        if digits.is_empty() {
            return;
        }
        match digits.parse() {
            Ok(number) => {
                numbers.push(number);
                rest.push('#');
            }
            Err(_) => rest.push_str(digits),
        }
        digits.clear();
    };
    for c in text.chars() {
        let exponent = c == 'e' && digits.ends_with(|d: char| d.is_ascii_digit());
        let sign = c == '-' && (digits.is_empty() || digits.ends_with('e'));
        if c.is_ascii_digit() || c == '.' && !digits.is_empty() || exponent || sign {
            digits.push(c);
        } else {
            take(&mut digits, &mut rest);
            rest.push(c);
        }
    }
    take(&mut digits, &mut rest);
    (rest, numbers)
}

fn same(committed: &str, fresh: &str) -> bool {
    let (a, b) = (split(&committed.replace("\r\n", "\n")), split(fresh));
    a.0 == b.0 && a.1.len() == b.1.len() && a.1.iter().zip(&b.1).all(|(x, y)| (x - y).abs() < 1e-12)
}

#[test]
fn the_projections_files_are_up_to_date() {
    let write = std::env::var_os("MAPALICIOUS_WRITE_WEB").is_some();
    let stale = "is out of date: run MAPALICIOUS_WRITE_WEB=1 cargo test -p mapalicious web";
    for (name, text) in [
        ("projections/generated.js", script()),
        ("projections/generated.wgsl", shader()),
        ("tests/nets.json", nets()),
        ("tests/frames.json", slid()),
    ] {
        if write {
            std::fs::write(web(name), &text).unwrap();
        }
        let committed = std::fs::read_to_string(web(name)).unwrap();
        assert!(same(&committed, &text), "web/{name} {stale}");
    }
}

#[test]
fn the_picker_offers_every_projection_by_its_title() {
    let page = std::fs::read_to_string(web("index.html"))
        .unwrap()
        .replace("\r\n", "\n");
    let (before, rest) = page
        .split_once("<select id=\"projection\" aria-label=\"Projection\">\n")
        .expect("a picker");
    let (found, after) = rest.split_once("    </select>").expect("its end");
    if std::env::var_os("MAPALICIOUS_WRITE_WEB").is_some() {
        let page = format!(
            "{before}<select id=\"projection\" aria-label=\"Projection\">\n{}    </select>{after}",
            options()
        );
        std::fs::write(web("index.html"), page).unwrap();
    } else {
        assert_eq!(found, options(), "web/index.html's picker is out of date");
    }
}

#[test]
fn numbers_are_compared_apart_from_the_text() {
    let (text, got) = split("vec3f(1.0, -2.5e-3) a-1 x2 e.");
    assert_eq!(text, "vec#f(#, #) a# x# e.");
    assert_eq!(got, [3.0, 1.0, -2.5e-3, -1.0, 2.0]);
    assert!(same("a 1.0000000000001\r\n", "a 1.0\n"));
    for other in ["a 1.00001", "b 1.0", "a 1.0 2"] {
        assert!(!same(other, "a 1.0"), "{other}");
    }
}
