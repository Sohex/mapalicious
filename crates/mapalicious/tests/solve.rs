//! The solver against the Python: its samples, its scores and its searches.
//! The quality runs, ten seeds on every test world, are ignored by default:
//!
//! ```sh
//! cargo test --release -p mapalicious --features rayon --test solve -- --ignored --nocapture
//! ```

use std::fmt::Write;
use std::time::Instant;

use mapalicious::{
    DetectOptions, Frame, FrameChoice, Image, LandMask, MissizedScope, Orientation, Priority,
    Projection, Samples, Score, Search, SearchOptions, Solution, Solver, TetraRect, Tier,
    detect_land,
};

mod support;

use mapalicious::lonlat_from_vector;
use support::{read_f64, read_i32, read_u8, repo_root};

const WORLDS: [&str; 7] = [
    "vesper",
    "earth-blue-marble",
    "earth-natural-earth",
    "synth-height",
    "synth-labelled",
    "synth-parchment",
    "synth-political",
];

/// What a share of the cut on land counts for beside the shape: what the search
/// is said to weigh it at.
const CUT_WEIGHT: f64 = 0.1;

fn vectors(name: &str) -> Vec<[f64; 3]> {
    let a = read_f64(name);
    a.data.chunks(3).map(|v| [v[0], v[1], v[2]]).collect()
}

/// The samples the Python searched.
fn pythons_samples() -> Samples {
    let file = |name: &str| format!("solver/samples/{name}.npy");
    Samples::from_parts(
        vectors(&file("border_vectors")),
        vectors(&file("interior_vectors")),
        read_f64(&file("interior_globe")).data,
        read_f64(&file("interior_excess")).data,
        read_u8(&file("interior_misscaled"))
            .data
            .iter()
            .map(|&v| v != 0)
            .collect(),
    )
    .unwrap()
}

/// A true land mask of the fixtures: white is land.
fn mask(name: &str) -> LandMask {
    let path = repo_root().join("fixtures").join(name);
    let image = image::open(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .into_luma8();
    let land: Vec<bool> = image.as_raw().iter().map(|&v| v >= 128).collect();
    LandMask::from_bools(image.width() as usize, image.height() as usize, &land).unwrap()
}

fn world(name: &str) -> LandMask {
    mask(&format!("testworlds/{name}_land.png"))
}

/// Holds [`Solver::score`] to the 100 orientations of a directory of fixtures.
fn check_scores(directory: &str, mask: &LandMask, samples: &Samples) {
    let solver = Solver::new(mask, samples).unwrap();
    let quats = read_f64(&format!("{directory}/metric_quaternions.npy"));
    let want = read_f64(&format!("{directory}/metrics.npy"));
    assert_eq!(quats.shape, [100, 4]);
    assert_eq!(want.shape, [100, 3]);
    for (i, (q, want)) in quats.data.chunks(4).zip(want.data.chunks(3)).enumerate() {
        let q = Orientation::new(q[0], q[1], q[2], q[3]).unwrap();
        let got = solver.score(q);
        for (name, got, want) in [
            ("cut", got.cut, want[0]),
            ("shape excess", got.shape_excess, want[1]),
            ("missized", got.misscaled, want[2]),
        ] {
            assert!(
                (got - want).abs() < 1e-3,
                "{directory} {i}: {name} {got} is not {want}"
            );
        }
    }
}

#[test]
fn scores_are_the_pythons_on_every_world() {
    let samples = pythons_samples();
    check_scores(
        "solver/synthetic",
        &mask("worlds/synthetic_land.png"),
        &samples,
    );
    for name in WORLDS {
        check_scores(&format!("solver-worlds/{name}"), &world(name), &samples);
    }
}

fn median(values: &[f64]) -> f64 {
    let mut values = values.to_vec();
    values.sort_unstable_by(f64::total_cmp);
    let n = values.len();
    f64::midpoint(values[(n - 1) / 2], values[n / 2])
}

/// 16,000 places along a map's border, walked round at one pace.
fn walk(map: &TetraRect) -> Vec<[f64; 3]> {
    const ROUND: u32 = 16_000;
    let extent = map.extent();
    let at = |x: f64, y: f64| map.inverse(x, y).unwrap();
    let (width, height) = (extent.x_max - extent.x_min, extent.y_max - extent.y_min);
    (0..ROUND)
        .map(|i| {
            let gone = (f64::from(i) + 0.5) / f64::from(ROUND) * 2.0 * (width + height);
            let (low, high) = (extent.y_min + 1e-4, extent.y_max - 1e-4);
            let (left, right) = (extent.x_min + 1e-4, extent.x_max - 1e-4);
            if gone < width {
                at(extent.x_min + gone, low)
            } else if gone < width + height {
                at(right, extent.y_min + (gone - width))
            } else if gone < 2.0 * width + height {
                at(extent.x_max - (gone - width - height), high)
            } else {
                at(left, extent.y_max - (gone - 2.0 * width - height))
            }
        })
        .collect()
}

/// The samples of `inside`, with the border of `map`.
fn bordered(map: &TetraRect, inside: &Samples) -> Samples {
    Samples::from_parts(
        walk(map),
        inside.interior().to_vec(),
        inside.globe().to_vec(),
        inside.excess().to_vec(),
        inside.misscaled().to_vec(),
    )
    .unwrap()
}

/// Every point of the grid that the Python takes its samples from, and 16,000
/// places along the border, walked round at one pace: what both searches'
/// samples are estimates of. Each place counts for its area scale.
fn every_point(map: &TetraRect) -> Samples {
    const STEP: f64 = 2e-5;
    let extent = map.extent();
    let at = |x: f64, y: f64| map.inverse(x, y).unwrap();
    let spread =
        |from: f64, to: f64, i: u32, n: u32| from + f64::from(i) / f64::from(n - 1) * (to - from);
    let points: Vec<(f64, f64)> = (0..265)
        .flat_map(|row| (0..460).map(move |column| (column, row)))
        .map(|(column, row)| {
            let margin = 3.0 * STEP;
            (
                spread(extent.x_min + margin, extent.x_max - margin, column, 460),
                spread(extent.y_min + margin, extent.y_max - margin, row, 265),
            )
        })
        .collect();
    // Anisotropy and area scale, as `distortion_fields` has them.
    let stretch: Vec<(f64, f64)> = points
        .iter()
        .map(|&(x, y)| {
            let slope = |a: [f64; 3], b: [f64; 3]| [0, 1, 2].map(|i| (a[i] - b[i]) / (2.0 * STEP));
            let dx = slope(at(x + STEP, y), at(x - STEP, y));
            let dy = slope(at(x, y + STEP), at(x, y - STEP));
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let (e, f, g) = (dot(dx, dx), dot(dx, dy), dot(dy, dy));
            let (trace, det) = (e + g, (e * g - f * f).max(1e-30));
            let disc = (trace * trace / 4.0 - det).max(0.0).sqrt();
            let ratio = (trace / 2.0 + disc) / (trace / 2.0 - disc).max(1e-30);
            (ratio.sqrt(), det.sqrt())
        })
        .collect();
    let areas: Vec<f64> = stretch.iter().map(|s| s.1).collect();
    let middle = median(&areas);
    Samples::from_parts(
        walk(map),
        points.iter().map(|&(x, y)| at(x, y)).collect(),
        stretch.iter().map(|s| s.1 / middle).collect(),
        stretch.iter().map(|s| (s.0 - 1.0).max(0.0)).collect(),
        stretch
            .iter()
            .map(|s| !(0.6..=1.67).contains(&(s.1 / middle)))
            .collect(),
    )
    .unwrap()
}

/// The orientations the Python's ten searches of a world found.
fn pythons_answers(record: &serde_json::Value) -> Vec<Orientation> {
    record["tetra-rect"]
        .as_object()
        .unwrap()
        .values()
        .map(|run| {
            let q = |i: usize| run["quaternion"][i].as_f64().unwrap();
            Orientation::new(q(0), q(1), q(2), q(3)).unwrap()
        })
        .collect()
}

fn medians(scores: &[Score]) -> (f64, Score) {
    let of =
        |value: fn(Score) -> f64| median(&scores.iter().map(|&s| value(s)).collect::<Vec<_>>());
    (
        of(tier_of),
        Score {
            cut: of(|s| s.cut),
            shape_excess: of(|s| s.shape_excess),
            misscaled: of(|s| s.misscaled),
            misscaled_local: of(|s| s.misscaled_local),
        },
    )
}

/// The most shape given up to the Python for fewer cuts, as a share of its.
const SHAPE_MARGIN: f64 = 0.015;

/// Worlds with cuts to be had for little shape. There the cut wanted is at
/// most [`FEWER`] of the Python's, which counts no cut.
const CUTS_TO_BE_HAD: [&str; 3] = ["earth-blue-marble", "synth-labelled", "synth-political"];
const FEWER: f64 = 2.0 / 3.0;

/// The most of each frame's cut that may be land, in the middle of ten seeds:
/// a little above what there was when these were written. Classic, wide, auto.
const MOST_CUT: [(&str, [f64; 3]); 6] = [
    ("vesper", [0.135, 0.025, 0.025]),
    ("earth-blue-marble", [0.008, 0.001, 0.001]),
    ("synth-height", [0.065, 0.001, 0.001]),
    ("synth-labelled", [0.001, 0.002, 0.002]),
    ("synth-parchment", [0.115, 0.001, 0.001]),
    ("synth-political", [0.08, 0.002, 0.002]),
];

/// The most that there may be at the default, 9% of the worst area with true
/// shapes, in the middle of ten seeds: the cut, the shape and the worst area,
/// each a little above what there was when these were written, and the tier of
/// every seed. No answer found for Vesper is within 9%.
const AT_DEFAULT: [(&str, [f64; 3], Tier); 6] = [
    ("vesper", [0.053, 0.277, 0.116], Tier::Wider),
    ("earth-blue-marble", [0.012, 0.251, 0.077], Tier::Usual),
    ("synth-height", [0.001, 0.269, 0.086], Tier::Usual),
    ("synth-labelled", [0.001, 0.263, 0.083], Tier::Usual),
    ("synth-parchment", [0.004, 0.211, 0.088], Tier::Usual),
    ("synth-political", [0.001, 0.243, 0.088], Tier::Usual),
];

/// What of ten seeds at the default is over [`AT_DEFAULT`]. Each answer's score
/// and tier must hold on places that neither the search nor the judge used.
fn over_at_default(
    name: &str,
    mask: &LandMask,
    solver: &Solver,
    judge: &Samples,
    dense: &Samples,
) -> Vec<String> {
    let map = TetraRect::new();
    let (_, most, tier) = AT_DEFAULT.iter().find(|m| m.0 == name).unwrap();
    let found: Vec<Solution> = (0..10)
        .map(|seed| {
            let options = SearchOptions {
                seed,
                ..SearchOptions::default()
            };
            solver.solve(options, judge, |_| {}).unwrap()
        })
        .collect();
    let mut over = Vec::new();
    for f in &found {
        let framed = map.clone().with_frame(f.frame);
        let walked = bordered(&framed, dense);
        let real = Solver::new(mask, &walked).unwrap().score(f.orientation);
        for (label, got, real, within) in [
            // A bank of the short side has 500 of the judge's samples.
            ("cut", f.score.cut, real.cut, 0.003),
            ("shape", f.score.shape_excess, real.shape_excess, 0.001),
            ("missized", f.score.misscaled, real.misscaled, 0.0015),
            (
                "corner",
                f.score.misscaled_local,
                real.misscaled_local,
                // A share of one zone, which is small.
                0.005,
            ),
        ] {
            assert!((got - real).abs() < within, "{name} {label}: {got} {real}");
        }
        if f.tier > *tier {
            over.push(format!("{name}: tier {:?}", f.tier));
        }
    }
    let scores: Vec<Score> = found.iter().map(|f| f.score).collect();
    let (_, middle) = medians(&scores);
    let tiers: Vec<Tier> = found.iter().map(|f| f.tier).collect();
    let worst = |of: fn(&Score) -> f64| scores.iter().map(of).fold(0.0, f64::max);
    println!(
        "{name} at the default: cut {:.4} shape {:.5} worst area {:.4} land {:.4}; worst cut \
         {:.4} corner {:.4}; {tiers:?}",
        middle.cut,
        middle.shape_excess,
        middle.misscaled_local,
        middle.misscaled,
        worst(|s| s.cut),
        worst(|s| s.misscaled_local),
    );
    let got = [middle.cut, middle.shape_excess, middle.misscaled_local];
    for ((label, got), &most) in ["cut", "shape", "worst area"].iter().zip(got).zip(most) {
        if got > most {
            over.push(format!("{name}: {label} {got:.5} at the default"));
        }
    }
    over
}

/// Over ten seeds on every world, the answers do as well as the Python's, which
/// seeks the best shape within its limits and counts no cut there. Both are
/// scored on [`every_point`], which weighs as the globe has it. The Python does
/// not (see `solve/samples.rs`), so its own tiers and scores, in `seed-stats`,
/// are not what its answers are worth, and are not used. No seed may be in a
/// worse tier than the Python's middle one. The medians may give up
/// [`SHAPE_MARGIN`] of shape, must cut no more, and must be as good with shape
/// and cut taken together, the last two within 0.0005. A tier better than the
/// Python's excuses the shape, alone and with the cut, since the limits come
/// first.
///
/// The Python has one frame, so it is the classic one that is held to it, at 3%
/// of all the land, its limit. The default, 9% of the worst area, is solved
/// too and keeps within [`AT_DEFAULT`]. The
/// wide frame is solved too: each frame and the better of the two keep within
/// [`MOST_CUT`], and `auto` gives seed for seed what the better gives alone.
#[test]
#[ignore = "two hundred and fifty searches: run in release"]
fn ten_seeds_do_as_well_as_the_python() {
    let map = TetraRect::new();
    let ours = Samples::new(&map);
    let judge = Samples::dense(&map);
    let dense = every_point(&map);
    // The dense samples are measured as the Python's are.
    let picks = read_i32("solver/samples/interior_pick.npy");
    let excess = read_f64("solver/samples/interior_excess.npy").data;
    let scale = read_f64("solver/samples/interior_scale.npy").data;
    for (at, &pick) in picks.data.iter().enumerate() {
        let pick = usize::try_from(pick).unwrap();
        assert!((dense.excess()[pick] - excess[at]).abs() < 1e-9);
        assert!((dense.globe()[pick] - scale[at]).abs() < 1e-9);
    }

    let mut short = Vec::new();
    // The two Earths share a mask, and so their searches.
    for name in WORLDS.into_iter().filter(|&n| n != "earth-natural-earth") {
        let mask = world(name);
        let solver = Solver::new(&mask, &ours).unwrap();
        let judged = Solver::new(&mask, &judge).unwrap();
        let truth = Solver::new(&mask, &dense).unwrap();
        let start = Instant::now();
        let held = |frame| -> Vec<Solution> {
            (0..10)
                .map(|seed| solve_in(frame, &solver, &judge, seed))
                .collect()
        };
        let found = held(FrameChoice::Classic);
        // What is reported holds on points that neither the search nor the
        // judge used.
        for f in &found {
            judged_so(&judged, f);
            let real = truth.score(f.orientation);
            assert!(tier_of(real) <= tier_number(f.tier), "{name}: {real:?}");
            // The missized is a share past a threshold, which a grid of this
            // size finds only to about 0.001, whichever way it is laid: on
            // Earth, with little cut, the two here differ by up to 0.0014.
            for (label, got, real, within) in [
                ("cut", f.score.cut, real.cut, 0.001),
                ("shape", f.score.shape_excess, real.shape_excess, 0.001),
                ("missized", f.score.misscaled, real.misscaled, 0.0015),
            ] {
                assert!((got - real).abs() < within, "{name} {label}: {got} {real}");
            }
        }
        let seconds = start.elapsed().as_secs_f64() / 10.0;
        let (wide, auto) = (held(FrameChoice::Wide), held(FrameChoice::Auto));
        check_wide(name, &wide, &mask, &judged, &dense);
        for ((auto, classic), wide) in auto.iter().zip(&found).zip(&wide) {
            let worth = |f: &Solution| {
                let merit = f.score.shape_excess + CUT_WEIGHT * f.score.cut;
                (f.tier, merit)
            };
            let better = if worth(wide) < worth(classic) {
                wide
            } else {
                classic
            };
            assert_eq!(auto, better, "{name}");
        }
        short.extend(over_the_most(name, [&found, &wide, &auto]));
        short.extend(over_at_default(name, &mask, &solver, &judge, &dense));

        let path = repo_root().join(format!("fixtures/seed-stats/{name}.json"));
        let record: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let python = pythons_answers(&record);
        assert_eq!(python.len(), 10);
        let tiers: Vec<f64> = found.iter().map(|f| tier_number(f.tier)).collect();

        let got: Vec<Score> = found.iter().map(|f| truth.score(f.orientation)).collect();
        let want: Vec<Score> = python.iter().map(|&q| truth.score(q)).collect();
        let worst = got.iter().map(|s| s.shape_excess).fold(0.0, f64::max);
        let merit = |scores: &[Score]| {
            let each: Vec<f64> = scores
                .iter()
                .map(|s| s.shape_excess + CUT_WEIGHT * s.cut)
                .collect();
            median(&each)
        };
        let (together, theirs) = (merit(&got), merit(&want));
        let ((tier, got), (their_tier, want)) = (medians(&got), medians(&want));
        println!("{name}: {seconds:.2} s a search; tier {tiers:?}");
        println!(
            "  tier {tier} ({their_tier})  shape {:.5} ({:.5}) worst {worst:.5}  cut {:.4} \
             ({:.4})  missized {:.4} ({:.4})",
            got.shape_excess, want.shape_excess, got.cut, want.cut, got.misscaled, want.misscaled,
        );
        println!("  shape and cut {together:.5} ({theirs:.5})");
        if tiers.iter().any(|&t| t > their_tier) {
            short.push(format!("{name}: tier"));
        }
        let rougher = got.shape_excess > want.shape_excess * (1.0 + SHAPE_MARGIN);
        let torn = got.cut > want.cut + 0.0005;
        let behind = together > theirs + 0.0005;
        // The cut is never excused: there is none to spare for a tier.
        if tier > their_tier || torn || ((rougher || behind) && tier >= their_tier) {
            short.push(format!("{name}: worse"));
        }
        if CUTS_TO_BE_HAD.contains(&name) && got.cut > want.cut * FEWER {
            short.push(format!("{name}: cuts left"));
        }
    }
    assert!(short.is_empty(), "behind the Python: {short:?}");
}

/// That an answer has the score its judge gave it. The judge scored it as
/// found, or upside down from that: half a turn of the globe under the map.
/// Turned over, its samples are the same to rounding. A wide answer's slide is
/// not the one with least cut, but cuts at most half a percent more than the
/// least, of the slides of both halves of the way round.
fn judged_so(judged: &Solver, found: &Solution) {
    let close = |got: Score| {
        let want = found.score;
        (got.shape_excess - want.shape_excess).abs() < 1e-9
            && (got.misscaled - want.misscaled).abs() < 1e-9
    };
    let Frame::Wide(_) = found.frame else {
        let got = judged.score(found.orientation);
        assert!(close(got), "{found:?}");
        assert!((got.cut - found.score.cut).abs() < 1e-9, "{found:?}");
        return;
    };
    let half = |x, y, z| Orientation::new(0.0, x, y, z).unwrap();
    let q = found.orientation;
    let as_judged = [q, half(1.0, 0.0, 0.0).then(q), half(0.0, 1.0, 0.0).then(q)];
    assert!(
        as_judged.into_iter().any(|q| {
            let score = judged.score_wide(q).unwrap().0;
            let other = judged.score_wide(half(0.0, 0.0, 1.0).then(q)).unwrap().0;
            let least = score.cut.min(other.cut);
            close(score) && (least - 1e-9..=least + 0.005 + 1e-9).contains(&found.score.cut)
        }),
        "{found:?}"
    );
}

/// The frames whose middle cut is over [`MOST_CUT`], from the answers of
/// classic, wide and auto.
fn over_the_most(name: &str, found: [&[Solution]; 3]) -> Vec<String> {
    let (_, most) = MOST_CUT.iter().find(|m| m.0 == name).unwrap();
    let mut over = Vec::new();
    for ((label, found), &most) in ["classic", "wide", "auto"].iter().zip(found).zip(most) {
        let cuts: Vec<f64> = found.iter().map(|f| f.score.cut).collect();
        let cut = median(&cuts);
        println!("{name} {label}: cut {cut:.4} of at most {most}");
        if cut > most {
            over.push(format!("{name}: {label} cuts {cut:.4}"));
        }
    }
    over
}

/// What is reported of wide answers holds along borders that neither the
/// search nor the judge used, each walked in the frame and slide it names, and
/// of the first, its shape and sizes on every point of that frame's own map.
fn check_wide(name: &str, found: &[Solution], mask: &LandMask, judged: &Solver, dense: &Samples) {
    let map = TetraRect::new();
    for (i, f) in found.iter().enumerate() {
        assert!(matches!(f.frame, Frame::Wide(_)), "{name}");
        judged_so(judged, f);
        let framed = map.clone().with_frame(f.frame);
        let samples = if i == 0 {
            every_point(&framed)
        } else {
            bordered(&framed, dense)
        };
        let real = Solver::new(mask, &samples).unwrap().score(f.orientation);
        assert!(tier_of(real) <= tier_number(f.tier), "{name}: {real:?}");
        for (label, got, real, within) in [
            ("cut", f.score.cut, real.cut, 0.003),
            ("shape", f.score.shape_excess, real.shape_excess, 0.001),
            ("missized", f.score.misscaled, real.misscaled, 0.0015),
        ] {
            assert!((got - real).abs() < within, "{name} {label}: {got} {real}");
        }
    }
}

/// 3% of all the land, which the Python limits and the recorded caps and scores
/// are for.
fn on_land() -> SearchOptions {
    SearchOptions {
        max_missized: 0.03,
        missized_scope: MissizedScope::Global,
        ..SearchOptions::default()
    }
}

/// A search small enough to run unoptimised.
fn short() -> SearchOptions {
    SearchOptions {
        trials: 2000,
        keep: 8,
        steps: [0.06, 0.02, 0.007, 0.003]
            .into_iter()
            .flat_map(|step| [step; 2])
            .collect(),
        tries: 32,
        ..on_land()
    }
}

fn bits(found: &Solution) -> ([u64; 4], [u64; 4], Tier) {
    let Score {
        cut,
        shape_excess,
        misscaled,
        misscaled_local,
    } = found.score;
    (
        found.orientation.quaternion().map(f64::to_bits),
        [cut, shape_excess, misscaled, misscaled_local].map(f64::to_bits),
        found.tier,
    )
}

/// The Python's best of 40000 random orientations is beaten by 2000 refined.
#[test]
fn refining_beats_the_pythons_best_random_trial() {
    let (mask, samples) = (mask("worlds/synthetic_land.png"), pythons_samples());
    let solver = Solver::new(&mask, &samples).unwrap();
    let found = solver.solve(short(), &samples, |_| {}).unwrap();
    // Its cost with the cut counted in: the least among the 32 best it kept.
    let penalised = read_f64("solver/synthetic/tetra_initial_penalised.npy");
    let metrics = read_f64("solver/synthetic/tetra_initial_metrics.npy");
    let best = penalised
        .data
        .iter()
        .zip(metrics.data.chunks(3))
        .map(|(p, m)| p + CUT_WEIGHT * m[0])
        .fold(f64::INFINITY, f64::min);
    let Score {
        cut,
        shape_excess,
        misscaled,
        ..
    } = found.score;
    // The cost that refinement descends: the Python's, and the cut.
    let cost = shape_excess
        + CUT_WEIGHT * cut
        + 20.0 * (cut - 0.11).max(0.0)
        + 6.0 * (misscaled - 0.03).max(0.0);
    assert!(cost < best, "{cost} {best}");
    assert_eq!(found.score, solver.score(found.orientation));
}

/// Bit for bit, on however many threads and in whatever batches.
#[test]
fn neither_threads_nor_batches_change_the_answer() {
    let (mask, samples) = (world("vesper"), Samples::new(&TetraRect::new()));
    let solver = Solver::new(&mask, &samples).unwrap();
    let judge = Samples::dense(&TetraRect::new());
    let want = bits(&solver.solve(short(), &judge, |_| {}).unwrap());
    for batch in [97, 1000, usize::MAX] {
        let options = SearchOptions { batch, ..short() };
        let got = solver.solve(options, &judge, |_| {}).unwrap();
        assert_eq!(bits(&got), want, "batches of {batch}");
    }
    #[cfg(feature = "rayon")]
    for threads in [1, 3, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let got = pool.install(|| solver.solve(short(), &judge, |_| {}).unwrap());
        assert_eq!(bits(&got), want, "{threads} threads");
    }
}

/// A scorer may give up on an orientation whose cut alone puts it over its
/// ceiling. The search must end where it would if every one were scored whole.
#[test]
fn stopping_early_changes_nothing() {
    let (mask, samples) = (world("vesper"), Samples::new(&TetraRect::new()));
    let solver = Solver::new(&mask, &samples).unwrap();
    let judge = Samples::dense(&TetraRect::new());
    let judge = Solver::new(&mask, &judge).unwrap();
    let run = |stop: bool, missized_scope, priority| {
        let options = SearchOptions {
            frame: FrameChoice::Classic,
            missized_scope,
            priority,
            ..short()
        };
        let mut search = Search::new(options).unwrap();
        let mut stopped = 0;
        while let Some(batch) = search.next_batch() {
            let batch = batch.to_vec();
            let ceilings = if stop {
                search.ceilings().to_vec()
            } else {
                vec![f64::INFINITY; batch.len()]
            };
            let scores = solver.score_batch(&batch, &ceilings, priority);
            // With the cut alone scored, no shape is given.
            stopped += scores.iter().filter(|s| s.shape_excess == 0.0).count();
            search.supply(&scores);
        }
        (bits(&search.finish(&judge).unwrap()), stopped)
    };
    for of in [MissizedScope::Global, MissizedScope::Local] {
        for priority in [Priority::Shapes, Priority::Cuts] {
            let (whole, none) = run(false, of, priority);
            let (early, some) = run(true, of, priority);
            assert_eq!(none, 0);
            assert!(some > 20, "too few stopped early to tell: {some}");
            assert_eq!(early, whole);
        }
    }
}

/// How much of the worst area is land, worked out from the map's own
/// function on a grid of its own, with nothing of the solver's samples: the
/// zone of a corner is every missized place within 30 degrees of it,
/// and no other is that near.
fn zoned(map: &TetraRect, mask: &LandMask, q: Orientation) -> f64 {
    const STEP: f64 = 2e-5;
    let (columns, rows) = (692_u32, 400_u32);
    let extent = map.extent();
    let (width, height) = (extent.x_max - extent.x_min, extent.y_max - extent.y_min);
    let at = |x: f64, y: f64| map.inverse(x, y).unwrap();
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let places: Vec<([f64; 3], f64)> = (0..columns * rows)
        .map(|i| {
            let x = extent.x_min + (f64::from(i % columns) + 0.5) / f64::from(columns) * width;
            let y = extent.y_min + (f64::from(i / columns) + 0.5) / f64::from(rows) * height;
            let slope = |a: [f64; 3], b: [f64; 3]| [0, 1, 2].map(|i| (a[i] - b[i]) / (2.0 * STEP));
            let dx = slope(at(x + STEP, y), at(x - STEP, y));
            let dy = slope(at(x, y + STEP), at(x, y - STEP));
            let det = dot(dx, dx) * dot(dy, dy) - dot(dx, dy).powi(2);
            (at(x, y), det.max(0.0).sqrt())
        })
        .collect();
    let middle = median(&places.iter().map(|p| p.1).collect::<Vec<_>>());
    let wrong: Vec<([f64; 3], f64)> = places
        .into_iter()
        .filter(|p| !(0.6..=1.67).contains(&(p.1 / middle)))
        .collect();
    let edge = 30f64.to_radians().cos() * 3f64.sqrt();
    [
        [1.0, 1.0, 1.0],
        [1.0, -1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [-1.0, -1.0, 1.0],
    ]
    .into_iter()
    .map(|corner| {
        let zone = wrong.iter().filter(|w| dot(w.0, corner) > edge);
        let (land, all) = zone.fold((0.0, 0.0), |(land, all), &(v, area)| {
            let (lon, lat) = lonlat_from_vector(q.rotate(v));
            (
                land + if mask.at(lon, lat) { area } else { 0.0 },
                all + area,
            )
        });
        land / all
    })
    .fold(0.0, f64::max)
}

/// The search's few samples and the judge's many give each corner's share as
/// the map itself does.
#[test]
fn both_sets_of_samples_give_the_worst_areas_share_of_land() {
    let map = TetraRect::new();
    let (samples, judge) = (Samples::new(&map), Samples::dense(&map));
    let mask = world("earth-natural-earth");
    let coarse = Solver::new(&mask, &samples).unwrap();
    let fine = Solver::new(&mask, &judge).unwrap();
    let mut most = 0.0_f64;
    for i in 0..6 {
        let t = f64::from(i);
        let q = Orientation::new(1.0, (t * 0.7).sin(), (t * 1.3).cos(), t / 3.0 - 1.0).unwrap();
        let want = zoned(&map, &mask, q);
        let got = fine.score(q).misscaled_local;
        assert!((got - want).abs() < 0.01, "{i}: {got} {want}");
        // The search's few samples find the zone's edge less well.
        let got = coarse.score(q).misscaled_local;
        assert!((got - want).abs() < 0.05, "{i}: {got} {want}");
        most = most.max(want);
    }
    // Or nothing was told apart.
    assert!(most > 0.2, "{most}");
}

/// Land that is just the neighbourhood of a corner fills that corner's zone,
/// and land everywhere else leaves every zone empty.
#[test]
fn a_zone_of_land_scores_one_and_a_zone_of_sea_nothing() {
    let map = TetraRect::new();
    let third = 1.0 / 3f64.sqrt();
    let corners = [
        [1.0, 1.0, 1.0],
        [1.0, -1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [-1.0, -1.0, 1.0],
    ];
    // Pixels within 25 degrees of any of the first `count` corners are `near`.
    let caps = |count: usize, near: bool| {
        let (width, height) = (720_u32, 360_u32);
        let land: Vec<bool> = (0..width * height)
            .map(|i| {
                let lon = f64::midpoint(f64::from(i % width), 0.5) - 180.0;
                let lat = 90.0 - f64::midpoint(f64::from(i / width), 0.5);
                let v = mapalicious::vector_from_lonlat(lon, lat);
                let by = corners[..count].iter().any(|c: &[f64; 3]| {
                    third * (c[0] * v[0] + c[1] * v[1] + c[2] * v[2]) > 25f64.to_radians().cos()
                });
                by == near
            })
            .collect();
        LandMask::from_bools(width as usize, height as usize, &land).unwrap()
    };
    for samples in [Samples::new(&map), Samples::dense(&map)] {
        for (mask, want) in [(caps(1, true), 1.0), (caps(4, false), 0.0)] {
            let got = Solver::new(&mask, &samples)
                .unwrap()
                .score(Orientation::IDENTITY);
            assert!((got.misscaled_local - want).abs() < 1e-12, "{got:?}");
        }
    }
}

/// Earth holds 3% of all its land missized by putting it on one continent,
/// which fills much of that corner. Held by the worst area instead, the
/// answer keeps to that, and gives a little shape or cut for it.
#[test]
fn a_local_limit_spares_what_a_limit_on_all_the_land_does_not() {
    let map = TetraRect::new();
    let (samples, judge) = (Samples::new(&map), Samples::dense(&map));
    let mask = world("earth-natural-earth");
    let solver = Solver::new(&mask, &samples).unwrap();
    let solve = |missized_scope, max_missized| {
        let options = SearchOptions {
            missized_scope,
            max_missized,
            ..short()
        };
        solver.solve(options, &judge, |_| {}).unwrap()
    };
    let (land, corner) = (
        solve(MissizedScope::Global, 0.03),
        solve(MissizedScope::Local, 0.07),
    );
    assert_eq!(land.missized_scope, MissizedScope::Global);
    assert_eq!(corner.missized_scope, MissizedScope::Local);
    assert_eq!((land.tier, corner.tier), (Tier::Usual, Tier::Usual));
    assert!(land.score.misscaled <= 0.03, "{land:?}");
    assert!(land.score.misscaled_local > 0.18, "{land:?}");
    assert!(corner.score.misscaled_local <= 0.07, "{corner:?}");
}

/// On Earth, held to 9% of the worst area, true shapes leave more of the
/// border on land for a little better shape than fewest cuts do.
#[test]
fn fewest_cuts_first_cuts_less_land_and_keeps_the_limits() {
    let map = TetraRect::new();
    let (samples, judge) = (Samples::new(&map), Samples::dense(&map));
    let mask = world("earth-natural-earth");
    let solver = Solver::new(&mask, &samples).unwrap();
    let solve = |priority| {
        let options = SearchOptions {
            max_missized: 0.09,
            missized_scope: MissizedScope::Local,
            priority,
            ..short()
        };
        solver.solve(options, &judge, |_| {}).unwrap()
    };
    let (shapes, cuts) = (solve(Priority::Shapes), solve(Priority::Cuts));
    assert_eq!(shapes.priority, Priority::Shapes);
    assert_eq!(cuts.priority, Priority::Cuts);
    assert_eq!((shapes.tier, cuts.tier), (Tier::Usual, Tier::Usual));
    assert!(cuts.score.misscaled_local <= 0.09, "{cuts:?}");
    assert!(
        cuts.score.cut < shapes.score.cut - 0.002,
        "{cuts:?} {shapes:?}"
    );
    assert!(
        cuts.score.shape_excess > shapes.score.shape_excess,
        "{cuts:?} {shapes:?}"
    );
}

fn solve_in(frame: FrameChoice, solver: &Solver, judge: &Samples, seed: u64) -> Solution {
    let options = SearchOptions {
        frame,
        seed,
        ..on_land()
    };
    solver.solve(options, judge, |_| {}).unwrap()
}

fn tier_number(tier: Tier) -> f64 {
    f64::from(u8::try_from(Tier::ALL.iter().position(|&t| t == tier).unwrap()).unwrap() + 1)
}

/// The strictest tier whose limits a score is within, from 1.
fn tier_of(score: Score) -> f64 {
    let at = Tier::ALL.iter().position(|tier| {
        let (cut, missized) = tier.limits(0.03);
        score.cut <= cut && score.misscaled <= missized
    });
    f64::from(u8::try_from(at.unwrap()).unwrap() + 1)
}

/// Solving a mask found by the look of a picture, and scoring the answer on the
/// true mask, does about as well as solving the true mask: the same tier or
/// better, and a shape no more than 0.02 worse, over ten seeds.
#[test]
#[ignore = "sixty searches: run in release"]
fn a_detected_mask_solves_nearly_as_well_as_the_true_one() {
    let map = TetraRect::new();
    let (samples, judge) = (Samples::new(&map), Samples::dense(&map));
    let mut short = Vec::new();
    for (name, picture) in [
        ("vesper", "vesper.jpg"),
        ("earth-blue-marble", "earth-blue-marble.jpg"),
        ("earth-natural-earth", "earth-natural-earth.jpg"),
    ] {
        let path = repo_root().join("fixtures/testworlds").join(picture);
        let image = image::open(path).unwrap().into_rgb8();
        let (width, height) = (image.width() as usize, image.height() as usize);
        let rgb = Image::new(width, height, image.as_raw()).unwrap();
        let detection = detect_land(&rgb, &DetectOptions::default());
        let truth = world(name);
        let exact = Solver::new(&truth, &samples).unwrap();
        let guess = Solver::new(&detection.mask, &samples).unwrap();
        let on_truth = |solver: &Solver| -> Vec<Score> {
            (0..10)
                .map(|seed| {
                    let found = solve_in(FrameChoice::Classic, solver, &judge, seed);
                    exact.score(found.orientation)
                })
                .collect()
        };
        let (want, got) = (on_truth(&exact), on_truth(&guess));
        let of = |scores: &[Score], value: fn(Score) -> f64| {
            median(&scores.iter().map(|&s| value(s)).collect::<Vec<_>>())
        };
        let mut said = format!("{name:20} confidence {:.2}", detection.confidence);
        for (label, scores) in [("true", &want), ("detected", &got)] {
            write!(
                said,
                " | {label}: tier {} shape {:.5} cut {:.4} missized {:.4}",
                of(scores, tier_of),
                of(scores, |s| s.shape_excess),
                of(scores, |s| s.cut),
                of(scores, |s| s.misscaled),
            )
            .unwrap();
        }
        let worst = got.iter().zip(&want);
        let worst = worst
            .map(|(g, w)| g.shape_excess - w.shape_excess)
            .fold(f64::MIN, f64::max);
        println!("{said} | worst seed's shape {worst:+.5}");
        if of(&got, tier_of) > of(&want, tier_of)
            || of(&got, |s| s.shape_excess) > of(&want, |s| s.shape_excess) + 0.02
        {
            short.push(name);
        }
    }
    // The detected mask of the Natural Earth picture used to lose Greenland, and
    // the search then put Greenland where it should not be. None is short now.
    assert!(short.is_empty(), "how detected masks solve: {short:?}");
}
