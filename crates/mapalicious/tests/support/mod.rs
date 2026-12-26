//! Shared by the tests: reading `fixtures/` and finding `refs/`. Another crate
//! can include it with `#[path]`.

// Each test binary that includes this uses only part of it.
#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};

/// An array from a `.npy` file, in C order.
#[derive(Debug, PartialEq)]
pub struct Array<T> {
    pub shape: Vec<usize>,
    pub data: Vec<T>,
}

/// An element type the reader knows.
pub trait Element: Sized {
    const DESCR: &'static str;
    const SIZE: usize;
    fn decode(bytes: &[u8]) -> Self;
}

impl Element for f64 {
    const DESCR: &'static str = "<f8";
    const SIZE: usize = 8;
    fn decode(bytes: &[u8]) -> Self {
        f64::from_le_bytes(bytes.try_into().expect("8 bytes"))
    }
}

impl Element for i32 {
    const DESCR: &'static str = "<i4";
    const SIZE: usize = 4;
    fn decode(bytes: &[u8]) -> Self {
        i32::from_le_bytes(bytes.try_into().expect("4 bytes"))
    }
}

impl Element for u8 {
    const DESCR: &'static str = "|u1";
    const SIZE: usize = 1;
    fn decode(bytes: &[u8]) -> Self {
        bytes[0]
    }
}

/// Parses version 1.0 `.npy` bytes holding exactly `T`.
pub fn parse<T: Element>(bytes: &[u8]) -> Result<Array<T>, String> {
    let rest = bytes
        .strip_prefix(b"\x93NUMPY\x01\x00")
        .ok_or("not a version 1.0 .npy file")?;
    let (len, rest) = rest.split_first_chunk().ok_or("no header length")?;
    let (header, body) = rest
        .split_at_checked(usize::from(u16::from_le_bytes(*len)))
        .ok_or("header is cut short")?;
    let header = std::str::from_utf8(header).map_err(|e| e.to_string())?;

    // The header is a Python dict that NumPy always writes in this order.
    let want = format!(
        "{{'descr': '{}', 'fortran_order': False, 'shape': (",
        T::DESCR
    );
    let dims = header
        .trim_end()
        .strip_prefix(&want)
        .and_then(|h| h.strip_suffix("), }"))
        .ok_or_else(|| format!("expected {} in C order, header is {header:?}", T::DESCR))?;
    let shape = dims
        .split(',')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| d.parse().map_err(|_| format!("bad dimension {d:?}")))
        .collect::<Result<Vec<usize>, _>>()?;

    let size = shape
        .iter()
        .try_fold(T::SIZE, |n, &d| n.checked_mul(d))
        .ok_or("shape overflows")?;
    if body.len() != size {
        return Err(format!(
            "shape {shape:?} needs {size} bytes, file has {}",
            body.len()
        ));
    }
    let data = body.chunks(T::SIZE).map(T::decode).collect();
    Ok(Array { shape, data })
}

pub fn repo_root() -> PathBuf {
    // Every crate sits at crates/<name>.
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Reads `.npy` file, panicking with its path if it is missing or malformed.
pub fn read<T: Element>(path: &Path) -> Array<T> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    parse(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn read_f64(name: &str) -> Array<f64> {
    read(&repo_root().join("fixtures").join(name))
}

pub fn read_i32(name: &str) -> Array<i32> {
    read(&repo_root().join("fixtures").join(name))
}

pub fn read_u8(name: &str) -> Array<u8> {
    read(&repo_root().join("fixtures").join(name))
}

/// The local reference data under `root`, or `None` with a message, for a test
/// to return early. CI and most machines do not have it.
pub fn refs_dir(root: &Path) -> Option<PathBuf> {
    let dir = root.join("refs/exoplasim-T42");
    if dir.is_dir() {
        return Some(dir);
    }
    // Not eprintln!, which the test harness swallows for a passing test.
    let _ = writeln!(
        std::io::stderr(),
        "SKIPPED: needs the reference data in {}",
        dir.display()
    );
    None
}
