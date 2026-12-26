//! The largest source in common use. This is alone in its file so that the
//! peak memory it measures is its own.

use mapalicious::{Orientation, RenderOptions, TetraRect, render_overwriting};

/// A field of `/proc/self/status` in MiB, where Linux says.
fn status_mib(field: &str) -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with(field))?;
    Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? / 1024)
}

/// Run it with
/// `cargo test --release -p mapalicious --features rayon --test large -- --ignored --nocapture`.
#[test]
#[ignore = "full size: 700 MB of source, and a release build"]
fn a_21600_wide_source_needs_little_more_than_itself() {
    let (width, height) = (21_600, 10_800);
    let mut data: Vec<u8> = (0..height)
        .flat_map(|row| (0..width).map(move |col| (col / 3 + row / 3) % 2))
        .flat_map(|on: usize| [if on == 0 { 0 } else { 200 }; 3])
        .collect();

    // Start the peak again from what is held now: the source.
    let reset = std::fs::write("/proc/self/clear_refs", "5").is_ok();
    let held = status_mib("VmRSS:");
    let start = std::time::Instant::now();
    let map = render_overwriting(
        (width, height),
        &mut data,
        &TetraRect::new(),
        Orientation::IDENTITY,
        &RenderOptions::default(),
    )
    .unwrap();
    let peak = status_mib("VmHWM:");
    println!(
        "rendered in {:.2?}; peak {peak:?} MiB, {held:?} MiB before (reset: {reset})",
        start.elapsed()
    );
    assert_eq!((map.width, map.height), (4000, 2309));
    if let (true, Some(peak), Some(held)) = (reset, peak, held) {
        assert!(
            peak < held + 300,
            "{} MiB more than the source",
            peak - held
        );
    }
}
