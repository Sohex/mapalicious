//! Damaged files: read or refused, never a panic, and never much memory.

#![cfg(feature = "netcdf")]

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use mapalicious_cli::Selection;
use mapalicious_cli::netcdf::Dataset;
use peak_alloc::PeakAlloc;

#[global_allocator]
static MEMORY: PeakAlloc = PeakAlloc;

/// Far more than any of these files needs, and far less than a header can ask
/// for.
const LIMIT: usize = 200 << 20;

fn try_all(bytes: Vec<u8>) {
    let Ok(file) = Dataset::from_bytes(bytes) else {
        return;
    };
    let _ = file.describe(&Selection::default());
    let _ = file.read(&Selection {
        var: Some("field".to_owned()),
        at: vec![("time".to_owned(), 1), ("level".to_owned(), 1)],
        ..Selection::default()
    });
    let _ = file.read(&Selection {
        var: Some("field".to_owned()),
        ..Selection::default()
    });
}

#[test]
fn truncated_and_altered_files_are_survived() {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/netcdf");
    let mut failures = Vec::new();
    let mut tried = 0;
    for name in [
        "base.nc",
        "extra-dims.nc",
        "format-cdf5.nc",
        "format-netcdf4-deflate.nc",
        "format-netcdf4-strings.nc",
    ] {
        let good = std::fs::read(samples.join(name)).unwrap();
        // The headers are at the front; sample the rest thinly.
        let places = (0..good.len().min(1200))
            .chain((1200..good.len().min(12_000)).step_by(29))
            .chain((12_000..good.len()).step_by(997));
        for at in places {
            let mut damaged = vec![good[..at].to_vec()];
            for value in [good[at] ^ 1, good[at] ^ 0x80, 0, 0xFF] {
                if value != good[at] {
                    let mut altered = good.clone();
                    altered[at] = value;
                    damaged.push(altered);
                }
            }
            for (kind, bytes) in damaged.into_iter().enumerate() {
                tried += 1;
                MEMORY.reset_peak_usage();
                if catch_unwind(AssertUnwindSafe(|| try_all(bytes))).is_err() {
                    failures.push(format!("{name} byte {at} kind {kind}: panic"));
                }
                let peak = MEMORY.peak_usage();
                if peak > LIMIT {
                    failures.push(format!("{name} byte {at} kind {kind}: {peak} bytes"));
                }
            }
        }
    }
    println!("{tried} damaged files");
    assert!(
        failures.is_empty(),
        "{}: {:#?}",
        failures.len(),
        &failures[..failures.len().min(20)]
    );
}
