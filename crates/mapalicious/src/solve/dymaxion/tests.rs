//! The scores against the Python's, on the attitudes and nets it found, and the
//! search's own rules.

#![allow(clippy::many_single_char_names, reason = "coordinates")]

use serde_json::Value;

use super::*;
use crate::tetra::mesh_support::{read_f64, read_i32, repo_root};

const WORLDS: [&str; 7] = [
    "vesper",
    "earth-blue-marble",
    "earth-natural-earth",
    "synth-height",
    "synth-labelled",
    "synth-parchment",
    "synth-political",
];

fn mask(path: &str) -> LandMask {
    let image = image::open(repo_root().join(path)).unwrap().into_luma8();
    let land: Vec<bool> = image.as_raw().iter().map(|&v| v >= 128).collect();
    LandMask::from_bools(image.width() as usize, image.height() as usize, &land).unwrap()
}

fn json(path: &str) -> Value {
    let text = std::fs::read_to_string(repo_root().join(path)).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

fn quaternion(value: &Value) -> Orientation {
    let q: Vec<f64> = value.as_array().unwrap().iter().map(number).collect();
    Orientation::new(q[0], q[1], q[2], q[3]).unwrap()
}

fn parents(value: &Value) -> [Option<usize>; 20] {
    let each: Vec<_> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| usize::try_from(v.as_i64().unwrap()).ok())
        .collect();
    each.try_into().unwrap()
}

#[track_caller]
fn near(got: f64, want: f64, within: f64) {
    assert!((got - want).abs() <= within, "{got} != {want}");
}

#[test]
fn the_sides_and_face_pairs_are_the_pythons() {
    let want = read_i32("solver/synthetic/dymaxion_face_pairs.npy");
    let got: Vec<i32> = face_pairs()
        .iter()
        .flat_map(|&(a, b, _)| [a, b])
        .map(|f| i32::try_from(f).unwrap())
        .collect();
    assert_eq!(got, want.data);
    let manifest = json("fixtures/solver/manifest.json");
    let want = &manifest["synthetic"]["dymaxion"]["edges"];
    assert_eq!(serde_json::to_value(edges()).unwrap(), *want);
}

#[test]
fn an_attitudes_land_is_the_pythons() {
    let mask = mask("fixtures/worlds/synthetic_land.png");
    let quats = read_f64("solver/synthetic/dymaxion_attitude_quaternions.npy");
    let costs = read_f64("solver/synthetic/dymaxion_attitude_cost.npy");
    assert_eq!(costs.data.len(), 1500);
    let edges = edges();
    for (q, &want) in quats.data.chunks(4).zip(&costs.data) {
        let q = Orientation::new(q[0], q[1], q[2], q[3]).unwrap();
        near(sides_land(&mask, &edges, q), want, 1e-15);
    }
    let manifest = json("fixtures/solver/manifest.json");
    let chosen = quaternion(&manifest["synthetic"]["dymaxion"]["chosen"]["quaternion"]);
    let want = read_f64("solver/synthetic/dymaxion_face_pair_land.npy");
    for (got, want) in pair_land(&mask, chosen).into_iter().zip(want.data) {
        near(got, want, 1e-15);
    }
}

/// Holds a net of the Python's, for its attitude, to what it scored it.
fn check_net(mask: &LandMask, theirs: &Value, what: &str) {
    let q = quaternion(&theirs["quaternion"]);
    let tree = parents(&theirs["tree_parent"]);
    near(
        sides_land(mask, &edges(), q),
        number(&theirs["edge_land"]),
        1e-15,
    );
    let got = candidate(tree, &face_pairs(), &pair_land(mask, q));
    near(got.torn, number(&theirs["torn"]), 1e-15);
    near(got.fill, number(&theirs["fill"]), 1e-12);
    near(
        2.5 * got.torn + 1.0 - got.fill,
        number(&theirs["choice_score"]),
        1e-12,
    );
    // Our turn of the net may be another of those that are as tight, so only
    // the box's area has to agree.
    let flat = unfold(&tree);
    let area = |angle| {
        let (width, height) = size(&turned(&flat, angle));
        width * height
    };
    near(area(got.angle), area(number(&theirs["angle"])), 1e-12);
    let (width, height) = size(&turned(&flat, number(&theirs["angle"])));
    near(got.aspect.max(1.0 / got.aspect), width / height, 1e-9);
    if let Some(score) = theirs.get("score") {
        near(got.score(), number(score), 1e-12);
    }
    // And the library takes it for a net.
    let listed: Vec<i64> = serde_json::from_value(theirs["tree_parent"].clone()).unwrap();
    DymaxionNet::new(&listed, got.angle).unwrap_or_else(|e| panic!("{what}: {e}"));
}

#[test]
fn a_net_scores_as_the_pythons() {
    let synthetic = mask("fixtures/worlds/synthetic_land.png");
    let manifest = json("fixtures/solver/manifest.json");
    let shortlist = manifest["synthetic"]["dymaxion"]["shortlist"]
        .as_array()
        .unwrap();
    assert_eq!(shortlist.len(), 8);
    for net in shortlist {
        check_net(&synthetic, net, "synthetic");
    }
    for world in WORLDS {
        let mask = mask(&format!("fixtures/testworlds/{world}_land.png"));
        let stats = json(&format!("fixtures/seed-stats/{world}.json"));
        let runs = stats["dymaxion"].as_object().unwrap();
        assert_eq!(runs.len(), 10);
        for run in runs.values() {
            check_net(&mask, run, world);
        }
    }
}

/// Following a tree's own pairs first gives that tree back, whatever else
/// comes after.
#[test]
fn the_tree_is_the_first_pairs_that_join() {
    let manifest = json("fixtures/solver/manifest.json");
    for net in manifest["synthetic"]["dymaxion"]["shortlist"]
        .as_array()
        .unwrap()
    {
        let want = parents(&net["tree_parent"]);
        let (mut order, torn): (Vec<_>, Vec<_>) = face_pairs()
            .into_iter()
            .map(|(a, b, _)| (a, b))
            .partition(|&(a, b)| joins(&want, a, b));
        assert_eq!(order.len(), 19);
        order.extend(torn);
        assert_eq!(spanning_tree(&order), want);
        order[..19].reverse();
        assert_eq!(spanning_tree(&order), want);
    }
}

#[test]
fn the_first_order_takes_the_most_land_first_and_the_rest_are_jittered() {
    let pairs = face_pairs();
    let all: Vec<(usize, usize)> = pairs.iter().map(|&(a, b, _)| (a, b)).collect();
    // Ten apart, so that no jitter changes which is more.
    let rising: Vec<f64> = (0..30).map(|i| f64::from(i) * 10.0).collect();
    let most_first: Vec<_> = all.iter().rev().copied().collect();
    for attempt in [0, 1, 6, 7] {
        assert_eq!(order(&pairs, &rising, 3, attempt), most_first);
    }
    // Among equals the higher faces come first, as the Python sorts them.
    assert_eq!(order(&pairs, &[0.5; 30], 3, 0), most_first);
    let jittered = |seed, attempt| order(&pairs, &[0.5; 30], seed, attempt);
    assert_ne!(jittered(3, 1), most_first);
    assert_ne!(jittered(3, 1), jittered(3, 8));
    assert_ne!(jittered(3, 1), jittered(4, 1));
    assert_eq!(jittered(3, 1), jittered(3, 1));
    let mut sorted = jittered(3, 1);
    sorted.sort_unstable();
    assert_eq!(sorted, all);
}

/// With no land to tell them apart, the pairs come by their noise alone: two
/// draws at a time from the attempt's own stream, the greatest first.
#[test]
fn the_noise_is_added_to_the_land() {
    let pairs = face_pairs();
    let mut rng = Rng::stream(3, Purpose::Net, 5);
    let noise: Vec<f64> = (0..15).flat_map(|_| rng.normal_pair()).collect();
    let mut want: Vec<usize> = (0..30).collect();
    want.sort_by(|&a, &b| noise[b].total_cmp(&noise[a]));
    let want: Vec<_> = want.iter().map(|&i| (pairs[i].0, pairs[i].1)).collect();
    assert_eq!(order(&pairs, &[0.0; 30], 3, 5), want);
}

#[test]
fn the_jitter_grows_over_seven_attempts() {
    for (attempt, want) in [(1, 0.08), (3, 0.18), (6, 0.33), (7, 0.03), (13, 0.33)] {
        near(jitter(attempt), want, 1e-15);
    }
}

#[test]
fn a_step_shrinks_from_the_first_to_a_twenty_fifth() {
    near(step(0, 300), 0.05, 1e-17);
    near(step(150, 300), 0.05 * 0.2, 1e-15);
    near(step(300, 300), 0.002, 1e-17);
}

/// The standard net's band and caps make a box 5.5 sides by 3 heights.
#[test]
fn the_box_is_the_tightest_and_lies_on_its_long_side() {
    let tree = parents(&serde_json::to_value(DymaxionNet::standard().tree_parent()).unwrap());
    let flat = unfold(&tree);
    let (long, short) = (5.5 * side(), 1.5 * 3.0_f64.sqrt() * side());
    for turn in [0.0, 0.3, 1.0, 2.0, -1.2] {
        let layout = turned(&flat, turn);
        let angle = best_turn(&layout);
        let (width, height) = size(&turned(&layout, angle));
        // Turns are tried two degrees apart.
        assert!(width > height, "{turn}");
        near(width * height, long * short, 0.2 * long * short);
    }
    // At a whole number of the steps the box is found exactly.
    let (width, height) = size(&turned(&flat, DymaxionNet::standard().angle()));
    near(width, long, 1e-12);
    near(height, short, 1e-12);
    for turn in [0.0, PI / 90.0, PI / 2.0, 100.0 * PI / 90.0] {
        let layout = turned(&flat, DymaxionNet::standard().angle() + turn);
        let (width, height) = size(&turned(&layout, best_turn(&layout)));
        near(width, long, 1e-12);
        near(height, short, 1e-12);
    }
}

/// A layout with no corners but these.
fn outline(corners: [[f64; 2]; 3]) -> Layout {
    [corners; 20]
}

#[test]
fn a_box_taller_than_wide_is_turned_onto_its_side() {
    // Tightest as it stands, and at a quarter turn, which is no tighter.
    let tall = outline([[0.0, 0.0], [0.5, 0.0], [0.5, 1.0]]);
    let mut rectangle = tall;
    rectangle[0] = [[0.0, 0.0], [0.0, 1.0], [0.5, 1.0]];
    near(best_turn(&rectangle), PI / 2.0, 1e-15);
    // As tall as sizes that are one may be: it is left as it stands.
    let mut square = outline([[0.0, 0.0], [1.0, 0.0], [1.0, LEVEL]]);
    square[0] = [[0.0, 0.0], [0.0, LEVEL], [1.0, LEVEL]];
    assert_eq!(best_turn(&square).to_bits(), 0);
}

#[test]
fn of_turns_that_are_as_tight_the_first_is_taken() {
    // A regular hexagon: its box is the same every sixth of a turn.
    let corner = |k: usize| {
        let turn = f64::from(u16::try_from(k).unwrap()) * PI / 3.0 + 0.1;
        [turn.cos(), turn.sin()]
    };
    let hexagon: Layout = std::array::from_fn(|i| [[0.0, 0.0], corner(i % 6), corner((i + 1) % 6)]);
    // The nearest of the steps of 2 degrees to the box's own turns, a corner
    // being at 5.7, is the twelfth, where it stands upright. Every fifteenth
    // step after is as tight.
    near(best_turn(&hexagon), 12.0 * PI / 90.0 + PI / 2.0, 1e-12);
    // A layout with no size at all has every turn as tight.
    assert_eq!(best_turn(&outline([[0.0; 2]; 3])).to_bits(), 0);
}

#[test]
fn torn_land_counts_most_then_waste_then_length() {
    let net = |torn, fill, aspect| Candidate {
        parents: [None; 20],
        angle: 0.0,
        torn,
        fill,
        aspect,
    };
    near(net(0.1, 0.6, 1.5).score(), 0.25 + 0.4, 1e-15);
    near(net(0.1, 0.6, 2.0).score(), 0.65, 1e-15);
    near(net(0.0, 1.0, 3.0).score(), 0.3, 1e-15);
}

fn quick() -> DymaxionOptions {
    DymaxionOptions {
        trials: 60,
        keep: 3,
        steps: 40,
        candidates: 30,
        ..DymaxionOptions::default()
    }
}

#[test]
fn the_shortlist_is_the_best_attitudes_best_first() {
    let mask = mask("fixtures/testworlds/vesper_land.png");
    let options = quick();
    let edges = edges();
    let land = |q| sides_land(&mask, &edges, q);
    let mut all: Vec<f64> = (0..options.trials)
        .map(|i| land(attitude(options.seed, i)))
        .collect();
    all.sort_by(f64::total_cmp);
    let got: Vec<f64> = shortlist(&mask, &options).into_iter().map(land).collect();
    assert_eq!(got.len(), 3);
    for (got, want) in got.into_iter().zip(all) {
        near(got, want, 0.0);
    }
}

#[test]
fn turning_an_attitude_to_suit_a_net_only_tears_less() {
    let mask = mask("fixtures/testworlds/vesper_land.png");
    let q = attitude(5, 0);
    let net = choose_net(&pair_land(&mask, q), 5, 30).unwrap();
    let sides = net.torn_sides();
    assert_eq!(sides.len(), 11);
    let torn = |q| candidate(net.parents, &face_pairs(), &pair_land(&mask, q)).torn;
    near(torn(q), net.torn, 0.0);
    let mut rng = Rng::stream(1, Purpose::Chain, 0);
    let got = refine(&mask, &sides, q, &mut rng, 100);
    assert!(torn(got) < torn(q) - 0.004, "{} {}", torn(got), torn(q));
    assert_eq!(refine(&mask, &sides, q, &mut rng, 0), q);
}

#[test]
fn rounds_of_turning_better_the_net_found() {
    let mask = mask("fixtures/testworlds/vesper_land.png");
    let with = |rounds| {
        let options = DymaxionOptions { rounds, ..quick() };
        solve_dymaxion(&mask, &options).unwrap()
    };
    let score =
        |s: &DymaxionSolution| 2.5 * s.torn + 1.0 - s.fill + 0.6 * (s.aspect / 2.0 - 1.0).max(0.0);
    let (none, two) = (with(0), with(2));
    assert!(score(&two) < score(&none) - 0.02, "{two:?} {none:?}");
    // The best of the shortlist, not just any of it.
    let options = DymaxionOptions {
        rounds: 0,
        ..quick()
    };
    for q in shortlist(&mask, &options) {
        let net = choose_net(&pair_land(&mask, q), options.seed, 30).unwrap();
        assert!(score(&none) <= net.score() + 1e-15);
    }
}

#[test]
fn a_search_with_nothing_to_do_is_refused() {
    let mask = mask("fixtures/testworlds/vesper_land.png");
    for options in [
        DymaxionOptions {
            trials: 0,
            ..quick()
        },
        DymaxionOptions { keep: 0, ..quick() },
        DymaxionOptions {
            candidates: 0,
            ..quick()
        },
    ] {
        assert_eq!(solve_dymaxion(&mask, &options), Err(SolveError::Options));
    }
    let sea = LandMask::from_bools(8, 4, &[false; 32]).unwrap();
    assert_eq!(solve_dymaxion(&sea, &quick()), Err(SolveError::NoLand(0.0)));
}
