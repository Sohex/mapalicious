//! Detection over many made-up worlds of many styles: how often it is used, how
//! often it is used and wrong, and how often a right mask is refused.
//!
//! ```sh
//! cargo test --release -p mapalicious --test detect_many -- --ignored --nocapture
//! ```
//!
//! `DETECT_WORLDS=FILE` and `DETECT_TEAL=FILE` also write a line for each world
//! of the two sets, to compare two versions world by world.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "pixel numbers and colours"
)]

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fmt::Write as _;

use mapalicious::{CONFIDENT, DetectOptions, Image, detect_land, vector_from_lonlat};

const W: usize = 512;
const H: usize = 256;
const WORLDS: u64 = 2000;

/// Numbers that look random, the same every time.
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        let mut random = Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for _ in 0..8 {
            random.next();
        }
        random
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// From 0 up to 1.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

/// A smooth wobble over the sphere, from about -1 to 1.
#[derive(Clone, Copy)]
struct Noise([([f64; 3], f64); 6]);

impl Noise {
    fn new(random: &mut Random, frequency: f64) -> Self {
        Self(std::array::from_fn(|_| {
            let way = [0, 1, 2].map(|_| random.between(-1.0, 1.0));
            let long = way.iter().map(|c| c * c).sum::<f64>().sqrt().max(0.1);
            let scale = frequency * random.between(0.7, 1.4) / long;
            (way.map(|c| c * scale), random.between(0.0, 2.0 * PI))
        }))
    }

    fn at(&self, v: [f64; 3]) -> f64 {
        self.0
            .iter()
            .map(|(k, phase)| (v[0] * k[0] + v[1] * k[1] + v[2] * k[2] + phase).sin())
            .sum::<f64>()
            / 2.2
    }
}

type Colour = [f64; 3];

fn mix(a: Colour, b: Colour, t: f64) -> Colour {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|k| a[k] * (1.0 - t) + b[k] * t)
}

/// A sea's family, and its deep and shallow colours.
const SEAS: [(&str, Colour, Colour); 14] = [
    ("blue", [30.0, 80.0, 150.0], [60.0, 130.0, 190.0]),
    ("blue", [120.0, 160.0, 210.0], [150.0, 190.0, 225.0]),
    ("dark", [2.0, 40.0, 80.0], [5.0, 75.0, 110.0]),
    ("dark", [12.0, 16.0, 28.0], [24.0, 34.0, 52.0]),
    ("teal", [6.0, 118.0, 128.0], [60.0, 185.0, 180.0]),
    ("teal", [40.0, 130.0, 120.0], [100.0, 185.0, 165.0]),
    ("grey-green", [72.0, 90.0, 80.0], [115.0, 132.0, 112.0]),
    ("grey-green", [120.0, 140.0, 128.0], [160.0, 175.0, 160.0]),
    ("green", [30.0, 90.0, 55.0], [70.0, 135.0, 90.0]),
    ("red", [110.0, 30.0, 28.0], [160.0, 60.0, 50.0]),
    ("purple", [60.0, 30.0, 90.0], [105.0, 70.0, 140.0]),
    ("grey", [85.0, 90.0, 95.0], [130.0, 134.0, 138.0]),
    ("cream", [232.0, 222.0, 190.0], [238.0, 230.0, 204.0]),
    ("black", [8.0, 8.0, 10.0], [22.0, 22.0, 26.0]),
];

/// Pairs of colours that land is painted between.
const LANDS: [(Colour, Colour); 8] = [
    ([80.0, 130.0, 60.0], [190.0, 160.0, 100.0]),
    ([40.0, 80.0, 35.0], [130.0, 110.0, 70.0]),
    // Deserts.
    ([215.0, 170.0, 110.0], [235.0, 200.0, 140.0]),
    ([180.0, 110.0, 70.0], [210.0, 150.0, 100.0]),
    // Parchment.
    ([190.0, 165.0, 110.0], [225.0, 205.0, 165.0]),
    ([100.0, 150.0, 40.0], [200.0, 180.0, 50.0]),
    // Grey rock, and dark ground.
    ([105.0, 95.0, 90.0], [160.0, 150.0, 135.0]),
    ([50.0, 35.0, 30.0], [95.0, 70.0, 50.0]),
];

const COUNTRIES: [Colour; 6] = [
    [232.0, 196.0, 104.0],
    [236.0, 148.0, 132.0],
    [156.0, 196.0, 112.0],
    [180.0, 150.0, 200.0],
    [240.0, 222.0, 150.0],
    [150.0, 200.0, 196.0],
];

const ICES: [Colour; 3] = [
    [242.0, 244.0, 246.0],
    [205.0, 220.0, 232.0],
    [222.0, 208.0, 178.0],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Paint {
    /// Mottled colours, the shallows round the coast.
    Relief,
    /// Flat countries.
    Political,
    /// Lines drawn on the sea and on the land.
    Hatched,
}

struct World {
    rgb: Vec<u8>,
    land: Vec<bool>,
    tags: [String; 3],
}

/// The continents: a direction and an angular radius in degrees each.
fn continents(random: &mut Random) -> Vec<([f64; 3], f64)> {
    let count = 1 + random.below(9);
    // Some worlds are mostly sea, and a few mostly land.
    let size = random.pick(&[14.0, 20.0, 26.0, 32.0, 32.0, 45.0]);
    (0..count)
        .map(|_| {
            let lat = random.between(-1.0, 1.0).asin().to_degrees();
            let lon = random.between(-180.0, 180.0);
            (
                vector_from_lonlat(lon, lat),
                size * random.between(0.5, 1.4),
            )
        })
        .collect()
}

#[allow(clippy::too_many_lines, reason = "one world, one recipe")]
fn world(seed: u64) -> World {
    let random = &mut Random::new(seed);
    let shapes = continents(random);
    let (ragged, fine) = (Noise::new(random, 7.0), Noise::new(random, 16.0));
    let (broad, rough, patch) = (
        Noise::new(random, 4.0),
        Noise::new(random, 28.0),
        Noise::new(random, 2.0),
    );
    let paint = match random.below(10) {
        0 => Paint::Political,
        1 => Paint::Hatched,
        _ => Paint::Relief,
    };
    let (family, mut deep, mut shallow) = SEAS[random.below(SEAS.len())];
    let shade = random.between(0.9, 1.1);
    let tint = [0, 1, 2].map(|_| random.between(-8.0, 8.0));
    for k in 0..3 {
        deep[k] = deep[k] * shade + tint[k];
        shallow[k] = shallow[k] * shade + tint[k];
    }
    let lands = [
        random.pick(&LANDS),
        random.pick(&LANDS),
        random.pick(&LANDS),
    ];
    // How mottled the land and the sea are: nothing makes a smooth desert.
    let land_texture = random.pick(&[0.0, 0.3, 1.0, 1.0, 1.5]);
    let sea_texture = random.pick(&[0.0, 0.3, 0.5, 1.0]);
    let shelf = random.pick(&[0.0, 2.0, 4.0, 7.0]);
    let grain = random.pick(&[0.0, 0.0, 3.0, 7.0, 12.0]);
    let outline = paint != Paint::Relief && random.one_in(2);

    // Polar ice: none, or caps with a hard edge, or sea ice fading out.
    let ice_colour = random.pick(&ICES);
    let caps = [0, 1].map(|_| {
        let kind = random.below(3);
        let from = random.between(55.0, 76.0);
        let soft = random.between(8.0, 20.0);
        (kind, from, soft)
    });
    let ice_texture = random.pick(&[0.0, 0.5, 1.0]);

    let mut rgb = Vec::with_capacity(3 * W * H);
    let mut land = Vec::with_capacity(W * H);
    for i in 0..W * H {
        let (col, row) = (i % W, i / W);
        let lon = (col as f64 + 0.5) / W as f64 * 360.0 - 180.0;
        let lat = 90.0 - (row as f64 + 0.5) / H as f64 * 180.0;
        let v = vector_from_lonlat(lon, lat);
        let inland = shapes
            .iter()
            .map(|&(c, radius)| {
                let dot: f64 = (0..3).map(|k| v[k] * c[k]).sum();
                radius * (1.0 + 0.22 * ragged.at(v) + 0.08 * fine.at(v))
                    - dot.clamp(-1.0, 1.0).acos().to_degrees()
            })
            .fold(-180.0, f64::max);
        let mut is_land = inland > 0.0;
        let mut colour = if is_land {
            if paint == Paint::Political {
                let country = (((lon + 180.0) / 24.0 + broad.at(v)).floor()
                    + ((lat + 90.0) / 30.0 + patch.at(v)).floor())
                .rem_euclid(6.0) as usize;
                COUNTRIES[country]
            } else {
                let region = ((patch.at(v) + 1.0) * 1.4).clamp(0.0, 2.9) as usize;
                let (low, high) = lands[region];
                let at = 0.5 + land_texture * (0.6 * broad.at(v) + 0.3 * rough.at(v));
                mix(low, high, at)
            }
        } else if paint == Paint::Political {
            deep
        } else {
            let near = if shelf > 0.0 {
                (1.0 + inland / shelf).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let at = near + sea_texture * (0.3 * broad.at(v) + 0.1 * rough.at(v));
            mix(deep, shallow, at)
        };
        // Caps, north then south. Ice is land unless it fades into the water.
        for (cap, &(kind, from, soft)) in caps.iter().enumerate() {
            let from_pole = if cap == 0 { lat } else { -lat };
            let at = from_pole + 4.0 * ragged.at(v) + 1.5 * fine.at(v) - from;
            let white = mix(
                ice_colour,
                [150.0, 165.0, 180.0],
                ice_texture * 0.25 * (broad.at(v) + rough.at(v)),
            );
            match kind {
                1 if at > 0.0 => {
                    colour = white;
                    is_land = true;
                }
                // Over land the ice still ends where it ends; over the sea it
                // thins to nothing.
                2 if is_land && at > 0.0 => colour = white,
                2 if !is_land => colour = mix(colour, white, at / soft + 0.5),
                _ => {}
            }
        }
        if paint == Paint::Hatched {
            let line = if is_land {
                rough.at(v) > 0.55
            } else {
                (row + (2.0 * fine.at(v)).round().max(-2.0) as usize).is_multiple_of(5)
            };
            if line {
                colour = mix(colour, [20.0, 18.0, 15.0], 0.6);
            }
        }
        if outline && inland.abs() < 0.8 {
            colour = [40.0, 32.0, 28.0];
        }
        let speck = (random.unit() - 0.5) * 2.0 * grain;
        rgb.extend(colour.map(|c| (c + speck).round().clamp(0.0, 255.0) as u8));
        land.push(is_land);
    }
    let ice = match (caps[0].0, caps[1].0) {
        (0, 0) => "no ice",
        (2, 2 | 0) | (0, 2) => "soft ice",
        _ => "hard ice",
    };
    let paint = match paint {
        Paint::Relief => "relief",
        Paint::Political => "political",
        Paint::Hatched => "hatched",
    };
    World {
        rgb,
        land,
        tags: [format!("sea {family}"), ice.to_owned(), paint.to_owned()],
    }
}

/// Where a world of [`teal_world`] has teal: the sea, then the land.
const TEAL_SEAS: [&str; 6] = ["blue", "teal", "teal, blue deep", "grey", "cream", "green"];
const TEAL_LANDS: [&str; 5] = [
    "green",
    "part teal",
    "teal shading in",
    "all teal",
    "one teal country",
];
/// Every pairing that is worth making, with and without shallows that pass
/// through teal between a blue sea and the coast.
const TEAL_KINDS: [(usize, usize, bool); 18] = [
    (0, 0, false),
    (0, 1, false),
    (0, 2, false),
    (0, 3, false),
    (0, 4, false),
    (0, 0, true),
    (0, 1, true),
    (0, 2, true),
    (0, 3, true),
    (0, 4, true),
    (1, 0, false),
    (2, 0, false),
    (3, 1, false),
    (3, 3, false),
    (4, 1, false),
    (4, 3, false),
    (5, 1, false),
    (5, 3, false),
];
const TEAL_WORLDS: u64 = 50 * TEAL_KINDS.len() as u64;

/// Teal plants or paint on land, dark to light.
const TEAL_GROUND: [(Colour, Colour); 3] = [
    ([20.0, 120.0, 110.0], [50.0, 170.0, 150.0]),
    ([30.0, 110.0, 100.0], [60.0, 150.0, 130.0]),
    ([10.0, 90.0, 95.0], [20.0, 130.0, 125.0]),
];

/// A world with teal in it, on the land, in the sea or both.
#[allow(clippy::too_many_lines, reason = "one world, one recipe")]
fn teal_world(seed: u64) -> World {
    let random = &mut Random::new(seed ^ 0x5EA);
    let (sea, land_kind, shallows) = TEAL_KINDS[(seed % TEAL_KINDS.len() as u64) as usize];
    let shapes = continents(random);
    let (ragged, fine) = (Noise::new(random, 7.0), Noise::new(random, 16.0));
    let (broad, rough, patch) = (
        Noise::new(random, 4.0),
        Noise::new(random, 28.0),
        Noise::new(random, 3.0),
    );
    let (deep, shallow) = match sea {
        0 | 2 => random.pick(&[
            ([20.0, 50.0, 100.0], [90.0, 150.0, 190.0]),
            ([30.0, 80.0, 150.0], [60.0, 130.0, 190.0]),
            ([8.0, 15.0, 50.0], [40.0, 60.0, 120.0]),
        ]),
        1 => random.pick(&[
            ([10.0, 110.0, 110.0], [90.0, 200.0, 190.0]),
            ([40.0, 130.0, 120.0], [100.0, 185.0, 165.0]),
        ]),
        3 => ([110.0, 120.0, 128.0], [150.0, 160.0, 165.0]),
        4 => ([225.0, 212.0, 180.0], [240.0, 230.0, 205.0]),
        _ => ([30.0, 90.0, 55.0], [70.0, 135.0, 90.0]),
    };
    let strait = random.pick(&[
        [60.0, 185.0, 158.0],
        [80.0, 200.0, 170.0],
        [45.0, 160.0, 140.0],
    ]);
    let shelf = random.pick(&[2.0, 4.0, 7.0, 12.0]);
    let ground = random.pick(&TEAL_GROUND);
    let (low, high) = random.pick(&[LANDS[0], LANDS[1], LANDS[2], LANDS[6]]);
    let texture = random.pick(&[0.0, 0.3, 1.0]);
    let grain = random.pick(&[0.0, 0.0, 3.0, 7.0]);
    // As a picture saved small and blown up again is.
    let blurred = random.one_in(3);
    // How much of the land the patches take.
    let share = random.between(-0.2, 0.5);

    let mut rgb = vec![[0.0; 3]; W * H];
    let mut land = Vec::with_capacity(W * H);
    for (i, pixel) in rgb.iter_mut().enumerate() {
        let (col, row) = (i % W, i / W);
        let lon = (col as f64 + 0.5) / W as f64 * 360.0 - 180.0;
        let lat = 90.0 - (row as f64 + 0.5) / H as f64 * 180.0;
        let v = vector_from_lonlat(lon, lat);
        let inland = shapes
            .iter()
            .map(|&(c, radius)| {
                let dot: f64 = (0..3).map(|k| v[k] * c[k]).sum();
                radius * (1.0 + 0.22 * ragged.at(v) + 0.08 * fine.at(v))
                    - dot.clamp(-1.0, 1.0).acos().to_degrees()
            })
            .fold(-180.0, f64::max);
        let mottle = 0.5 + texture * (0.6 * broad.at(v) + 0.3 * rough.at(v));
        *pixel = if inland > 0.0 {
            let plain = mix(low, high, mottle);
            let teal = mix(ground.0, ground.1, mottle);
            match land_kind {
                1 if patch.at(v) > share => teal,
                2 => mix(plain, teal, (patch.at(v) - share) * 1.5),
                3 => teal,
                4 => {
                    let country = (((lon + 180.0) / 36.0 + broad.at(v)).floor()
                        + ((lat + 90.0) / 45.0 + patch.at(v)).floor())
                    .rem_euclid(6.0) as usize;
                    if country == 0 {
                        [80.0, 200.0, 185.0]
                    } else {
                        COUNTRIES[country]
                    }
                }
                _ => plain,
            }
        } else {
            let near = (1.0 + inland / shelf).clamp(0.0, 1.0);
            let colour = mix(deep, shallow, mottle - 0.5 + near);
            // Teal seas have their own shallows.
            if shallows {
                mix(colour, strait, near * 1.3)
            } else if sea == 2 {
                mix(deep, mix([60.0, 185.0, 170.0], strait, 0.5), near * 1.5)
            } else {
                colour
            }
        };
        land.push(inland > 0.0);
    }
    if blurred {
        let before = rgb.clone();
        for (i, colour) in rgb.iter_mut().enumerate() {
            let (row, col) = (i / W, i % W);
            *colour = [0.0; 3];
            for r in [row.saturating_sub(1), row, (row + 1).min(H - 1)] {
                for c in [col + W - 1, col, col + 1] {
                    for k in 0..3 {
                        colour[k] += before[r * W + c % W][k] / 9.0;
                    }
                }
            }
        }
    }
    let rgb = rgb
        .iter()
        .flat_map(|colour| {
            let speck = (random.unit() - 0.5) * 2.0 * grain;
            colour.map(|c| (c + speck).round().clamp(0.0, 255.0) as u8)
        })
        .collect();
    let shallows = if shallows {
        "teal shallows"
    } else {
        "no shallows"
    };
    World {
        rgb,
        land,
        tags: [
            format!("sea {}", TEAL_SEAS[sea]),
            format!("land {}", TEAL_LANDS[land_kind]),
            shallows.to_owned(),
        ],
    }
}

#[derive(Clone, Copy, Default)]
struct Count {
    worlds: u32,
    used: u32,
    wrong: u32,
    refused_right: u32,
}

/// Runs detection over made worlds and counts how it did, by tag and by the
/// whole of the tags. `file` names a variable that may ask for a line for each.
fn run(worlds: u64, make: fn(u64) -> World, file: &str) -> BTreeMap<String, Count> {
    let mut counts: BTreeMap<String, Count> = BTreeMap::new();
    let mut lines = String::new();
    for seed in 0..worlds {
        let world = make(seed);
        let image = Image::new(W, H, &world.rgb).unwrap();
        let got = detect_land(&image, &DetectOptions::default());
        let (mut same, mut all) = (0.0, 0.0);
        for (i, &land) in world.land.iter().enumerate() {
            let weight = (((i / W) as f64 + 0.5) / H as f64 * PI).sin();
            all += weight;
            if got.mask.get(i / W, i % W) == land {
                same += weight;
            }
        }
        let right = same / all;
        let used = got.confidence >= CONFIDENT;
        let kind = world.tags.join(", ");
        for tag in world.tags.iter().chain([&"all".to_owned(), &kind]) {
            let count = counts.entry(tag.clone()).or_default();
            count.worlds += 1;
            count.used += u32::from(used);
            count.wrong += u32::from(used && right < 0.95);
            count.refused_right += u32::from(!used && right >= 0.95);
        }
        writeln!(
            lines,
            "{seed} {right:.4} {:.3} {:?} {kind}",
            got.confidence, got.doubt
        )
        .unwrap();
    }
    for (tag, count) in &counts {
        // The first set's kinds are too many to list.
        if file == "DETECT_TEAL" || !tag.contains(", ") {
            println!(
                "{tag:52} {:5} worlds, {:4} used, {:3} used and under 95% right, {:4} refused \
                 though right",
                count.worlds, count.used, count.wrong, count.refused_right
            );
        }
    }
    if let Some(path) = std::env::var_os(file) {
        std::fs::write(path, lines).unwrap();
    }
    counts
}

#[test]
#[ignore = "two thousand worlds: run in release"]
fn detection_is_seldom_sure_and_wrong() {
    // All of these have ice that fades out, which nothing yet tells apart. No
    // change should add to them.
    let all = run(WORLDS, world, "DETECT_WORLDS")["all"];
    assert!(all.wrong <= 8, "{} sure and wrong", all.wrong);
}

#[test]
#[ignore = "many worlds: run in release"]
fn teal_on_land_is_not_taken_for_water() {
    // These were as sure and as wrong before teal was ever taken for water:
    // shallows read as land, mostly. No change should add to them.
    let all = run(TEAL_WORLDS, teal_world, "DETECT_TEAL")["all"];
    assert!(all.wrong <= 35, "{} sure and wrong", all.wrong);
}
