//! Writes the files the web viewer gets from the library, so that the page holds
//! no copy of the smoothing or of any number the two share: `generated.js`,
//! `generated.wgsl` and `table.bin` in `web/`.
//!
//! The test here fails when they are out of date. To write them:
//!
//! ```sh
//! MAPALICIOUS_WRITE_WEB=1 cargo test -p mapalicious web_files
//! ```
//!
//! It is compiled for tests only, so the library itself still does no file I/O.

mod projections;

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::render::lines::{FULL_LINES, LINES};
use crate::render::sampling::USUAL;
use crate::tetra::smooth::FINE;
use crate::tetra::spline::STENCIL;
use crate::tetra::{BLEND, CORNERS, SQRT_3, VERTEX, smoothed_weights};
use crate::{
    BACKGROUND, COAST_TINT, LAND_TINT, MissizedScope, Priority, RenderOptions, SEA_TINT, Tier,
};

/// The weights in `table.bin` are whole multiples of `2^-QUANTUM_BITS`.
const QUANTUM_BITS: i32 = 19;

/// The barycentric integers of one of each set that symmetry carries to one
/// another: descending, in rows of equal smallest, the order of `table.bin`.
fn rows() -> Vec<Vec<[u8; 3]>> {
    let n = FINE;
    (0..=n / 3)
        .map(|k| {
            ((n - k).div_ceil(2)..=n - 2 * k)
                .map(|i| [i, n - k - i, k])
                .collect()
        })
        .collect()
}

/// What a row's next value is expected to be, from those before it: the
/// polynomial through the last three, or through as many as there are.
fn predict(before: &[i32]) -> i32 {
    match *before {
        [] => 0,
        [a] => a,
        [a, b] => 2 * b - a,
        [.., a, b, c] => 3 * c - 3 * b + a,
    }
}

/// How far the first two corner weights, taken to sum to 1, are from those of
/// flat interpolation, in quanta.
fn residuals(weights: [f64; 3], [i, j, _]: [u8; 3]) -> [i32; 2] {
    let sum: f64 = weights.iter().sum();
    let quanta = f64::from(1 << QUANTUM_BITS);
    [(weights[0], i), (weights[1], j)].map(|(weight, c)| {
        let residual = (weight / sum - f64::from(c) / f64::from(FINE)) * quanta;
        #[allow(clippy::cast_possible_truncation, reason = "well under 2^19")]
        let residual = residual.round() as i32;
        residual
    })
}

/// `table.bin`: for the first weight of every orbit and then the second, what
/// [`predict`] misses by, zigzag coded in 16 bits, all the low bytes before all
/// the high ones.
fn table() -> Vec<u8> {
    let weights = smoothed_weights();
    let rows = rows();
    let mut codes = Vec::new();
    for component in 0..2 {
        for row in &rows {
            let mut before = Vec::new();
            for &ijk in row {
                let weight = weights[usize::from(ijk[0])][usize::from(ijk[1])];
                let value = residuals(weight, ijk)[component];
                let miss = value - predict(&before);
                let zigzag = (miss << 1) ^ (miss >> 31);
                codes.push(u16::try_from(zigzag).expect("fits 16 bits").to_le_bytes());
                before.push(value);
            }
        }
    }
    codes
        .iter()
        .map(|c| c[0])
        .chain(codes.iter().map(|c| c[1]))
        .collect()
}

/// The values [`table`] holds, both weights of each orbit in turn.
fn decode(bytes: &[u8]) -> Option<Vec<i32>> {
    let rows = rows();
    let orbits: usize = rows.iter().map(Vec::len).sum();
    if bytes.len() != orbits * 4 {
        return None;
    }
    let (low, high) = bytes.split_at(orbits * 2);
    let mut codes = low
        .iter()
        .zip(high)
        .map(|(&low, &high)| i32::from(u16::from_le_bytes([low, high])));
    let mut values = Vec::new();
    for _ in 0..2 {
        for row in &rows {
            let mut before = Vec::new();
            for _ in row {
                let zigzag = codes.next()?;
                let value = predict(&before) + ((zigzag >> 1) ^ -(zigzag & 1));
                before.push(value);
                values.push(value);
            }
        }
    }
    Some(values)
}

const HEADER: &str = "// Written by crates/mapalicious/src/web.rs. Do not edit.\n";

fn list<T: ToString>(items: impl IntoIterator<Item = T>) -> String {
    let items: Vec<String> = items.into_iter().map(|i| i.to_string()).collect();
    items.join(", ")
}

/// `generated.js`: what unpacking the table and laying out the page need.
fn script() -> String {
    let n = FINE;
    let corners = list(CORNERS.map(|c| format!("[{}]", list(c))));
    // The eight faces of a period: those whose corners are (i, j), (i+1, j) and
    // (i, j+1), and their half turns about the origin.
    let mut faces = Vec::new();
    for [i, j] in [[0_i8, 0], [0, 1], [1, 0], [1, 1]] {
        let [a, b] = [i, j].map(|c| usize::from(c != 0));
        let face = list([VERTEX[a][b], VERTEX[1 - a][b], VERTEX[a][1 - b]]);
        for step in [1, -1] {
            faces.push(format!("[{}, {}, {step}, {face}]", step * i, step * j));
        }
    }
    let faces = list(faces);
    format!(
        "{HEADER}export const N = {n};\n\
         export const QUANTUM = 2 ** -{QUANTUM_BITS};\n\
         export const WIDTH = {SQRT_3}; // of the rectangle, whose height is 1\n\
         export const CORNERS = [{corners}];\n\
         // Each: the first corner in face sides, the direction, and the corners.\n\
         export const FACES = [{faces}];\n"
    )
}

fn vec3(colour: [f64; 3]) -> String {
    format!("vec3f({})", list(colour.map(|c| format!("{c:?}"))))
}

/// `generated.wgsl`: the constants the shader shares with the library.
fn shader() -> String {
    let stencil = list(STENCIL.map(|(i, j)| format!("vec2i({i}, {j})")));
    let spacing = RenderOptions::default()
        .graticule
        .expect("the default has a graticule");
    let background = vec3(BACKGROUND.map(f64::from));
    let count = LINES.len();
    let mut lines = String::new();
    let mut colours = String::new();
    for line in LINES {
        let spacing = line.spacing.unwrap_or(spacing);
        let meridians = u8::from(line.meridians);
        let _ = writeln!(
            lines,
            "  vec4f({:?}, {:?}, {spacing:?}, {meridians}.0),",
            line.half_width, line.alpha
        );
        let _ = writeln!(colours, "  {},", vec3(line.colour));
    }
    format!(
        "{HEADER}const TABLE_N: i32 = {FINE};\n\
         const BLEND: f32 = {BLEND:?};\n\
         const SQRT_3: f32 = {SQRT_3:?};\n\
         const STENCIL = array<vec2i, 12>({stencil});\n\
         const BACKGROUND: vec3f = {background};\n\
         const SUPERSAMPLE: f32 = {USUAL}.0;\n\
         const FULL_LINES: f32 = {FULL_LINES:?};\n\
         // Half width, alpha, degrees between lines, and 1 for meridians.\n\
         const LINES = array<vec4f, {count}>(\n{lines});\n\
         const LINE_COLOURS = array<vec3f, {count}>(\n{colours});\n"
    )
}

/// `ondemand/tints.wgsl`: the colours the command line marks a mask with.
fn tints() -> String {
    let [land, sea, coast] =
        [LAND_TINT, SEA_TINT, COAST_TINT].map(|c| vec3(c.map(|level| f64::from(level) / 255.0)));
    format!(
        "{HEADER}const LAND_TINT: vec3f = {land};\n\
         const SEA_TINT: vec3f = {sea};\n\
         const COAST_TINT: vec3f = {coast};\n"
    )
}

fn web(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../web")
        .join(name)
}

/// `ondemand/generated.js`: what may be chosen of a search for the tetrahedral
/// rectangle, and where each choice starts.
fn choices() -> String {
    let names = |names: [&str; 2]| list(names.map(|name| format!("{name:?}")));
    let shares = names(MissizedScope::ALL.map(MissizedScope::name));
    let priorities = names(Priority::ALL.map(Priority::name));
    let percent = |share: f64| share * 100.0;
    let limits = list(
        MissizedScope::ALL.map(|of| format!("{:?}: {}", of.name(), percent(of.default_limit()))),
    );
    let cut = percent(Tier::Usual.limits(1.0).0);
    format!(
        "{HEADER}// What a limit on missized land may be a share of, and what may come first,\n\
         // each numbered as Solve::new takes it, the first being the default.\n\
         export const SCOPES = [{shares}];\n\
         export const PRIORITIES = [{priorities}];\n\
         // The default limit on each share, and the most of the cut on land by the\n\
         // usual limits, in percent.\n\
         export const LIMITS = {{{limits}}};\n\
         export const MOST_CUT = {cut};\n"
    )
}

#[test]
fn the_web_files_are_up_to_date() {
    let texts = [
        ("generated.js", script()),
        ("generated.wgsl", shader()),
        ("ondemand/tints.wgsl", tints()),
        ("ondemand/generated.js", choices()),
    ];
    let table = table();
    if std::env::var_os("MAPALICIOUS_WRITE_WEB").is_some() {
        for (name, text) in &texts {
            std::fs::write(web(name), text).unwrap();
        }
        std::fs::write(web("table.bin"), &table).unwrap();
    }
    let stale = "is out of date: run MAPALICIOUS_WRITE_WEB=1 cargo test -p mapalicious web_files";
    for (name, text) in &texts {
        let committed = std::fs::read_to_string(web(name)).unwrap();
        assert_eq!(&committed.replace("\r\n", "\n"), text, "web/{name} {stale}");
    }
    // Within a quantum, since a value near half way can round either way with
    // another platform's maths library.
    let committed = decode(&std::fs::read(web("table.bin")).unwrap());
    let fresh = decode(&table).unwrap();
    let close = committed.is_some_and(|committed| {
        committed
            .iter()
            .zip(&fresh)
            .all(|(a, b)| (a - b).abs() <= 1)
    });
    assert!(close, "web/table.bin {stale}");
}

/// The packing loses no more than the rounding, and keeps one of each orbit.
#[test]
fn the_table_unpacks_to_the_weights() {
    let weights = smoothed_weights();
    let rows = rows();
    let orbits: Vec<[u8; 3]> = rows.concat();
    // The partitions of 128 into at most three parts.
    assert_eq!(orbits.len(), 1430);
    let mut seen = std::collections::HashSet::new();
    for [i, j, k] in &orbits {
        assert!(i >= j && j >= k && i + j + k == FINE);
        assert!(seen.insert([i, j, k]), "{i} {j} {k} twice");
    }
    let values = decode(&table()).unwrap();
    assert_eq!(values.len(), 2 * orbits.len());
    let (first, second) = values.split_at(orbits.len());
    let quantum = 1.0 / f64::from(1 << QUANTUM_BITS);
    for ((&[i, j, _], &a), &b) in orbits.iter().zip(first).zip(second) {
        let w = weights[usize::from(i)][usize::from(j)];
        let sum: f64 = w.iter().sum();
        for (residual, c, weight) in [(a, i, w[0]), (b, j, w[1])] {
            let got = f64::from(c) / f64::from(FINE) + f64::from(residual) * quantum;
            assert!((got - weight / sum).abs() <= quantum / 2.0, "{i} {j}");
        }
    }
    assert!(decode(&table()[1..]).is_none());
}

#[test]
fn a_row_is_predicted_by_its_last_values() {
    // Constant, linear and quadratic runs are met exactly.
    assert_eq!(predict(&[]), 0);
    assert_eq!(predict(&[5]), 5);
    assert_eq!(predict(&[2, 5]), 8);
    assert_eq!(predict(&[1, 4, 9]), 16);
    assert_eq!(predict(&[100, 1, 4, 9]), 16);
}
