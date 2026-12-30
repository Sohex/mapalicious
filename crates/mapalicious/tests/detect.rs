//! Telling land from sea: on the test worlds, on worlds made up here, and on
//! pictures that are no map at all.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "pixel numbers and colours"
)]

use std::f64::consts::PI;
use std::path::PathBuf;

use mapalicious::{CONFIDENT, DetectOptions, Detection, Doubt, Ice, Image, LandMask, detect_land};

const W: usize = 512;
const H: usize = 256;

/// Longitude, latitude and unit vector of a pixel's centre.
fn place(i: usize, width: usize, height: usize) -> (f64, f64, [f64; 3]) {
    let lon = ((i % width) as f64 + 0.5) / width as f64 * 2.0 * PI - PI;
    let lat = PI / 2.0 - ((i / width) as f64 + 0.5) / height as f64 * PI;
    (
        lon,
        lat,
        mapalicious::vector_from_lonlat(lon.to_degrees(), lat.to_degrees()),
    )
}

/// A wobble over the sphere, from about -1 to 1.
fn wobble(v: [f64; 3], frequency: f64) -> f64 {
    let [x, y, z] = v.map(|c| c * frequency);
    ((x + 2.0 * y).sin() + (y + 2.0 * z + 1.0).sin() + (z + 2.0 * x + 2.0).sin()) / 3.0
}

/// How far a place is inside the nearest continent's ragged edge, in degrees;
/// negative outside. One continent lies on the antimeridian.
fn inland(v: [f64; 3]) -> f64 {
    const CONTINENTS: [(f64, f64, f64); 5] = [
        (175.0, 10.0, 30.0),
        (-70.0, 35.0, 33.0),
        (20.0, -20.0, 35.0),
        (-60.0, -45.0, 18.0),
        (80.0, 45.0, 24.0),
    ];
    CONTINENTS
        .iter()
        .map(|&(lon, lat, radius)| {
            let c = mapalicious::vector_from_lonlat(lon, lat);
            let dot: f64 = (0..3).map(|k| v[k] * c[k]).sum();
            radius * (1.0 + 0.2 * wobble(v, 7.0)) - dot.clamp(-1.0, 1.0).acos().to_degrees()
        })
        .fold(-180.0, f64::max)
}

fn mix(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|k| (f64::from(a[k]) * (1.0 - t) + f64::from(b[k]) * t).round() as u8)
}

struct World {
    rgb: Vec<u8>,
    land: Vec<bool>,
}

/// A world painted by `paint`, which is given the place and how far inland.
fn world(paint: impl Fn(f64, f64, [f64; 3], f64) -> [u8; 3]) -> World {
    let (rgb, land): (Vec<_>, Vec<_>) = (0..W * H)
        .map(|i| {
            let (lon, lat, v) = place(i, W, H);
            let inside = inland(v);
            (paint(lon, lat, v, inside), inside > 0.0)
        })
        .unzip();
    World {
        rgb: rgb.concat(),
        land,
    }
}

const DEEP: [u8; 3] = [30, 80, 150];
const SHALLOW: [u8; 3] = [60, 130, 190];
const GREEN: [u8; 3] = [80, 130, 60];
const TAN: [u8; 3] = [190, 160, 100];

fn relief(v: [f64; 3], inside: f64) -> [u8; 3] {
    if inside > 0.0 {
        mix(GREEN, TAN, 0.5 + wobble(v, 11.0))
    } else {
        mix(DEEP, SHALLOW, 0.5 + wobble(v, 5.0))
    }
}

fn detect(width: usize, height: usize, rgb: &[u8]) -> Detection {
    detect_land(
        &Image::new(width, height, rgb).unwrap(),
        &DetectOptions::default(),
    )
}

/// The share of the globe's area on which a mask agrees with the truth.
impl World {
    /// The share of the globe's area where `is` holds.
    fn share(&self, is: impl Fn(usize) -> bool) -> f64 {
        let (mut held, mut all) = (0.0, 0.0);
        for i in 0..self.land.len() {
            let weight = place(i, W, H).1.cos();
            all += weight;
            held += if is(i) { weight } else { 0.0 };
        }
        held / all
    }
}

fn right(mask: &LandMask, width: usize, height: usize, truth: impl Fn(usize) -> bool) -> f64 {
    let (mut same, mut all) = (0.0, 0.0);
    for i in 0..width * height {
        let (lon, lat, _) = place(i, width, height);
        let weight = lat.cos();
        all += weight;
        if mask.at(lon.to_degrees(), lat.to_degrees()) == truth(i) {
            same += weight;
        }
    }
    same / all
}

#[track_caller]
fn found(world: &World, least: f64) -> Detection {
    let got = detect(W, H, &world.rgb);
    let share = right(&got.mask, W, H, |i| world.land[i]);
    assert!(
        share >= least,
        "{share} right, {} {:?}",
        got.confidence,
        got.doubt
    );
    assert!(
        got.confidence >= CONFIDENT,
        "{} {:?}",
        got.confidence,
        got.doubt
    );
    got
}

#[test]
fn a_blue_sea_with_green_land_is_found() {
    let got = found(&world(|_, _, v, inside| relief(v, inside)), 0.99);
    assert_eq!((got.mask.width(), got.mask.height()), (W, H));
    assert!(got.unsure < 0.01, "{}", got.unsure);
}

#[test]
fn a_lake_is_land_and_an_inland_sea_is_not() {
    // Water inside the continent at 20 east, 20 south: a degree and a half
    // across the middle of one, eight of the other.
    for (radius, land) in [(1.5, true), (8.0, false)] {
        let paint = |_: f64, _: f64, v: [f64; 3], inside: f64| {
            let c = mapalicious::vector_from_lonlat(20.0, -20.0);
            let dot: f64 = (0..3).map(|k| v[k] * c[k]).sum();
            let water = dot.clamp(-1.0, 1.0).acos().to_degrees() < radius;
            if water { DEEP } else { relief(v, inside) }
        };
        let got = detect(W, H, &world(paint).rgb);
        assert_eq!(got.mask.at(20.0, -20.0), land, "{radius}");
    }
}

#[test]
fn land_ice_is_land_and_sea_ice_is_sea() {
    const WHITE: [u8; 3] = [242, 244, 246];
    // A polar cap of land with a hard edge, and sea ice fading out over ten
    // degrees round the other pole.
    let paint = |_: f64, lat: f64, v: [f64; 3], inside: f64| {
        let lat = lat.to_degrees() + 3.0 * wobble(v, 9.0);
        if lat < -68.0 {
            WHITE
        } else {
            mix(
                relief(v, inside),
                WHITE,
                if inside > 0.0 {
                    0.0
                } else {
                    (lat - 62.0) / 10.0
                },
            )
        }
    };
    let mut world = world(paint);
    for (i, land) in world.land.iter_mut().enumerate() {
        let (_, lat, v) = place(i, W, H);
        if lat.to_degrees() + 3.0 * wobble(v, 9.0) < -68.0 {
            *land = true;
        }
    }
    found(&world, 0.98);
}

#[test]
fn a_painted_map_with_a_sea_that_is_hardly_blue_is_found() {
    let got = found(
        &world(|lon, lat, _, inside| {
            let paints = [[232, 196, 104], [236, 148, 132], [156, 196, 112]];
            let country =
                (((lon + 0.1) / PI * 6.0).floor() + (lat * 4.0).floor()).rem_euclid(3.0) as usize;
            if inside > 1.0 {
                paints[country]
            } else if inside > 0.0 {
                [90, 84, 100]
            } else {
                [214, 207, 222]
            }
        }),
        0.98,
    );
    assert!(got.unsure < 0.05, "{}", got.unsure);
}

#[test]
fn grid_lines_lettering_and_a_title_box_are_taken_out() {
    let mut world = world(|_, _, v, inside| relief(v, inside));
    let mut draw = |i: usize, colour: [u8; 3]| world.rgb[3 * i..3 * i + 3].copy_from_slice(&colour);
    for i in 0..W * H {
        let (col, row) = (i % W, i / W);
        if col % 32 == 0 || row % 32 == 16 {
            draw(i, [60, 60, 70]);
        }
        // A word out at sea, in strokes.
        if (123..133).contains(&row) && (60..110).contains(&col) && col % 3 != 0 {
            draw(i, [245, 245, 245]);
        }
        // A box of title, at sea.
        if (200..225).contains(&row) && (380..450).contains(&col) {
            draw(i, [240, 220, 160]);
        }
    }
    let got = found(&world, 0.98);
    assert!(!got.mask.get(212, 415), "the box");
    assert!(!world.land[128 * W + 61]);
    assert!(!got.mask.get(128, 61), "the word");
}

#[track_caller]
fn refused(width: usize, height: usize, rgb: &[u8], why: &[Doubt]) {
    let got = detect(width, height, rgb);
    assert!(got.confidence < CONFIDENT, "{}", got.confidence);
    assert!(
        got.doubt.is_some_and(|d| why.contains(&d)),
        "{:?}, not one of {why:?}",
        got.doubt
    );
}

/// Bytes that look random, the same every time.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect()
}

#[test]
fn what_cannot_be_told_is_not_claimed() {
    let grey = world(|_, _, _, inside| [(120.0 + inside).clamp(0.0, 255.0) as u8; 3]);
    refused(W, H, &grey.rgb, &[Doubt::Grey]);
    let black_and_white = world(|_, _, _, inside| [u8::from(inside > 0.0) * 255; 3]);
    refused(W, H, &black_and_white.rgb, &[Doubt::Grey]);
    let sepia = world(|_, _, _, inside| {
        if inside > 0.0 {
            [207, 179, 128]
        } else {
            [210, 186, 138]
        }
    });
    refused(W, H, &sepia.rgb, &[Doubt::NoSea]);
    // One flat colour, blue and green.
    refused(W, H, &DEEP.repeat(W * H), &[Doubt::NoLand]);
    refused(W, H, &GREEN.repeat(W * H), &[Doubt::NoSea]);
    refused(
        W,
        H,
        &noise(3 * W * H),
        &[
            Doubt::NoSea,
            Doubt::ScatteredSea,
            Doubt::Colours,
            Doubt::Ice,
        ],
    );
    // A green sea and black land: the colours say nothing right.
    let night = world(|_, _, _, inside| {
        if inside > 0.0 {
            [35, 30, 40]
        } else {
            [95, 145, 110]
        }
    });
    refused(W, H, &night.rgb, &[Doubt::NoSea]);
    // Three flat blues and no telling which of them is countries.
    let blues = world(|lon, _, _, inside| {
        let third = ((lon / PI + 1.1) * 1.5).floor().rem_euclid(3.0) as usize;
        if inside <= 0.0 {
            [[168, 196, 232], [120, 150, 220], [60, 110, 190]][third]
        } else {
            [232, 196, 104]
        }
    });
    refused(W, H, &blues.rgb, &[Doubt::Paints]);
    // A photograph of hills under the sky, which wraps round no globe.
    let photo: Vec<u8> = (0..W * H)
        .flat_map(|i| {
            let (x, y) = ((i % W) as f64, (i / W) as f64);
            if y < 130.0 + 20.0 * (x / 50.0).sin() {
                mix([120, 170, 235], [210, 240, 235], y / 200.0)
            } else {
                mix([60, 100, 50], [150, 130, 50], x / W as f64)
            }
        })
        .collect();
    refused(W, H, &photo, &[Doubt::Seam]);
}

#[test]
fn a_picture_of_another_shape_is_doubted() {
    let world = world(|_, _, v, inside| relief(v, inside));
    let got = detect(W, H - 40, &world.rgb[..3 * W * (H - 40)]);
    assert!(got.confidence < CONFIDENT, "{}", got.confidence);
}

#[test]
fn odd_sizes_give_a_mask_and_no_confidence() {
    for (width, height) in [(1, 1), (1, 40), (40, 1), (3, 2), (5000, 2)] {
        let got = detect(width, height, &noise(3 * width * height));
        assert!(got.confidence < CONFIDENT, "{width} {height}");
        assert_eq!(got.mask.width(), width.min(2048));
    }
}

#[test]
fn a_picture_turned_gives_its_mask_turned() {
    let mut world = world(|_, lat, v, inside| {
        let pale = (lat.to_degrees().abs() - 55.0 + 8.0 * wobble(v, 6.0)) / 8.0;
        mix(relief(v, inside), [240, 243, 245], pale)
    });
    // Speckle, for plenty of small regions and ties.
    for (value, shake) in world.rgb.iter_mut().zip(noise(3 * W * H)) {
        if shake > 240 {
            *value = shake;
        }
    }
    let got = detect(W, H, &world.rgb);
    for turn in [1, 137, 256, 511] {
        let mut turned = world.rgb.clone();
        for row in turned.chunks_mut(3 * W) {
            row.rotate_right(3 * turn);
        }
        let other = detect(W, H, &turned).mask;
        let same =
            (0..W * H).all(|i| other.get(i / W, (i % W + turn) % W) == got.mask.get(i / W, i % W));
        assert!(same, "{turn}");
    }
}

#[test]
fn a_little_brighter_darker_or_smaller_is_the_same_answer() {
    let world = world(|_, _, v, inside| relief(v, inside));
    for percent in [90_u32, 110] {
        let rgb: Vec<u8> = world
            .rgb
            .iter()
            .map(|&v| (u32::from(v) * percent / 100).min(255) as u8)
            .collect();
        found(
            &World {
                rgb,
                land: world.land.clone(),
            },
            0.99,
        );
    }
    for (width, height) in [(510, 255), (384, 192)] {
        let rgb: Vec<u8> = (0..width * height)
            .flat_map(|i| {
                let (col, row) = ((i % width) * W / width, (i / width) * H / height);
                world.rgb[3 * (row * W + col)..][..3].to_vec()
            })
            .collect();
        let got = detect(width, height, &rgb);
        let share = right(&got.mask, W, H, |i| world.land[i]);
        assert!(
            share >= 0.985 && got.confidence >= CONFIDENT,
            "{width}: {share}"
        );
    }
}

#[test]
fn a_wide_picture_is_worked_on_at_2048() {
    let rgb: Vec<u8> = (0..4096 * 2048)
        .flat_map(|i| if i % 4096 < 2048 { GREEN } else { DEEP })
        .collect();
    let got = detect(4096, 2048, &rgb);
    assert_eq!((got.mask.width(), got.mask.height()), (2048, 1024));
    assert!(!got.mask.get(500, 1500) && got.mask.get(500, 500));
}

#[test]
fn a_colour_group_turns_from_land_to_sea_and_back() {
    let world = world(|_, _, v, inside| relief(v, inside));
    let mut got = detect(W, H, &world.rgb);
    let before = got.mask.clone();
    let area: f64 = got.groups.iter().map(|g| g.area).sum();
    assert!((area - 1.0).abs() < 1e-12, "{area}");
    let group = (0..got.groups.len())
        .filter(|&g| got.groups[g].land)
        .max_by(|&a, &b| got.groups[a].area.total_cmp(&got.groups[b].area))
        .unwrap();
    let was = got.groups[group].colour;
    got.flip(group);
    assert!(!got.groups[group].land);
    assert_eq!(got.groups[group].colour, was);
    let lost = before.land_fraction() - got.mask.land_fraction();
    let area = got.groups[group].area;
    assert!(lost > 0.5 * area && lost < 1.01 * area, "{lost} {area}");
    for i in 0..W * H {
        // Nothing turns to land.
        assert!(before.get(i / W, i % W) || !got.mask.get(i / W, i % W));
    }
    got.flip(group);
    // The group's pixels that the colour alone did not make land are land now.
    assert!(got.groups[group].land);
    assert!(got.mask.land_fraction() >= before.land_fraction());
}

/// How far a place is from a longitude and latitude, in degrees.
fn from(v: [f64; 3], lon: f64, lat: f64) -> f64 {
    let c = mapalicious::vector_from_lonlat(lon, lat);
    let dot: f64 = (0..3).map(|k| v[k] * c[k]).sum();
    dot.clamp(-1.0, 1.0).acos().to_degrees()
}

// Neither is blue enough to be sea on that account.
const TEAL_DEEP: [u8; 3] = [30, 125, 118];
const TEAL_SHALLOW: [u8; 3] = [60, 185, 170];
const SNOW: [u8; 3] = [242, 244, 246];

#[test]
fn a_teal_sea_is_found_shallows_and_all() {
    let world = world(|_, _, v, inside| {
        if inside > 0.0 {
            mix(GREEN, TAN, 0.5 + wobble(v, 11.0))
        } else {
            mix(TEAL_DEEP, TEAL_SHALLOW, 1.0 + inside / 6.0)
        }
    });
    // Whether it is sure enough is another matter: the mask is right.
    let got = detect(W, H, &world.rgb);
    let share = right(&got.mask, W, H, |i| world.land[i]);
    assert!(share >= 0.99, "{share}");
}

#[test]
fn too_little_teal_to_be_a_sea_is_read_as_it_was_without_it() {
    let world = world(|_, _, v, inside| {
        if inside > 0.0 {
            mix(GREEN, TAN, 0.5 + wobble(v, 11.0))
        } else {
            let wide = if from(v, 20.0, -20.0) < 90.0 {
                12.0
            } else {
                0.1
            };
            mix([30, 80, 150], TEAL_SHALLOW, 1.0 + inside / wide)
        }
    });
    // A fringe of shallows, too narrow to make a teal sea, stays with the land
    // as its colour says.
    let teal = |i: usize| world.rgb[3 * i + 1] > world.rgb[3 * i + 2] && !world.land[i];
    let share = world.share(teal);
    assert!(share > 0.01 && share < 0.05, "{share}");
    let got = detect(W, H, &world.rgb);
    let right = right(&got.mask, W, H, |i| world.land[i] || teal(i));
    assert!(right >= 0.99, "{right}");
}

#[test]
fn a_teal_lake_beside_a_blue_sea_is_land() {
    // Far larger than a lake that is given to the land for its size alone.
    let paint = |_: f64, _: f64, v: [f64; 3], inside: f64| {
        if from(v, 20.0, -20.0) < 8.0 {
            TEAL_SHALLOW
        } else {
            relief(v, inside)
        }
    };
    let got = detect(W, H, &world(paint).rgb);
    assert!(got.mask.at(20.0, -20.0));
}

#[test]
fn ice_fading_into_a_teal_sea_is_sea() {
    // Cream ice, which fades into teal through a muted green.
    const CREAM: [u8; 3] = [222, 208, 178];
    let paint = |_: f64, lat: f64, v: [f64; 3], inside: f64| {
        if inside > 0.0 {
            return mix(GREEN, TAN, 0.5 + wobble(v, 11.0));
        }
        let past = lat.to_degrees().abs() + 3.0 * wobble(v, 9.0) - 68.0;
        mix(TEAL_DEEP, CREAM, past / 16.0 + 0.5)
    };
    let got = detect(W, H, &world(paint).rgb);
    for lat in [84.0, -84.0] {
        assert!(!got.mask.at(-120.0, lat), "{lat}");
    }
}

#[test]
fn a_small_island_of_ice_is_land() {
    // 0.3% of the globe, which lettering out at sea might also cover.
    let paint = |_: f64, _: f64, v: [f64; 3], inside: f64| {
        if from(v, -140.0, 5.0) < 6.5 {
            SNOW
        } else {
            relief(v, inside)
        }
    };
    let got = detect(W, H, &world(paint).rgb);
    assert!(got.mask.at(-140.0, 5.0));
}

/// Where the ice of [`icy`] is.
const HARD: (f64, f64) = (-140.0, 5.0);
const SOFT: (f64, f64) = (135.0, -25.0);
const PEAKS: (f64, f64) = (20.0, -20.0);
const ISLET: (f64, f64) = (-15.0, 30.0);
const ROCK: (f64, f64) = (75.0, -45.0);

/// The usual world with a disc of hard-edged ice at sea, a disc of sea ice that
/// fades out, snow inland, a small round island and one of grey rock.
fn icy() -> World {
    world(|_, _, v, inside| {
        let near = |(lon, lat): (f64, f64)| from(v, lon, lat);
        if near(HARD) < 12.0 || near(PEAKS) < 6.0 {
            SNOW
        } else if near(ROCK) < 8.0 {
            [110, 110, 110]
        } else if near(ISLET) < 4.0 {
            GREEN
        } else {
            mix(relief(v, inside), SNOW, (20.0 - near(SOFT)) / 12.0)
        }
    })
}

#[test]
fn ice_is_taken_for_land_or_sea_as_asked_and_nothing_else_is() {
    let world = icy();
    let image = Image::new(W, H, &world.rgb).unwrap();
    let mut got = detect_land(&image, &DetectOptions::default());
    assert!(got.has_ice());
    assert_eq!(got.ice(), Ice::Auto);
    let at = |mask: &LandMask| [HARD, SOFT, PEAKS].map(|(lon, lat)| mask.at(lon, lat));
    assert_eq!(at(&got.mask), [true, false, true]);
    let auto = got.mask.clone();
    for (ice, want) in [
        (Ice::Land, [true, true, true]),
        (Ice::Sea, [false, false, true]),
        (Ice::Auto, [true, false, true]),
    ] {
        got.set_ice(ice);
        assert_eq!((got.ice(), at(&got.mask)), (ice, want), "{ice:?}");
        // Grey says no more than ice does, but is not pale.
        assert!(got.mask.at(ROCK.0, ROCK.1), "{ice:?}");
        // Told beforehand, the same.
        let mut options = DetectOptions::default();
        options.ice = ice;
        let told = detect_land(&image, &options);
        assert_eq!((told.ice(), &told.mask), (ice, &got.mask), "{ice:?}");
    }
    assert_eq!(got.mask, auto);

    // Only the ice changes, and whatever was mended stays.
    let (lon, lat) = ISLET;
    let (row, col) = got.mask.pixel(lon, lat);
    got.flip_region(row, col);
    for ice in [Ice::Sea, Ice::Auto] {
        got.set_ice(ice);
        assert!(!got.mask.at(lon, lat), "{ice:?}");
    }
    got.flip_region(row, col);

    // Turned about, ice taken for land is sea and the other way, and says so.
    for (before, after) in [
        (Ice::Land, Ice::Sea),
        (Ice::Sea, Ice::Land),
        (Ice::Auto, Ice::Auto),
    ] {
        got.set_ice(before);
        got.invert();
        assert_eq!(got.ice(), after, "{before:?}");
        let turned = got.mask.clone();
        got.set_ice(after);
        assert_eq!(got.mask, turned, "{before:?}");
        got.invert();
        assert_eq!(got.ice(), before);
    }

    // All turned about, ice is still what it is called, and as found is turned.
    got.invert();
    got.set_ice(Ice::Land);
    // The snow inland is not: it stays as it was turned.
    assert_eq!(at(&got.mask), [true, true, false]);
    got.set_ice(Ice::Auto);
    assert_eq!(at(&got.mask), [false, true, false]);
}

#[test]
fn groups_follow_the_ice() {
    let world = icy();
    let mut got = detect(W, H, &world.rgb);
    let white = (0..got.groups.len())
        .find(|&g| got.groups[g].colour.iter().all(|&c| c > 235))
        .expect("a group of white");
    got.set_ice(Ice::Sea);
    let as_sea = got.groups[white].land;
    got.set_ice(Ice::Land);
    assert!(!as_sea && got.groups[white].land);
}

#[test]
fn a_world_without_ice_has_none_to_choose() {
    let world = world(|_, _, v, inside| relief(v, inside));
    let mut got = detect(W, H, &world.rgb);
    assert!(!got.has_ice());
    let before = got.mask.clone();
    got.set_ice(Ice::Sea);
    got.set_ice(Ice::Land);
    assert_eq!(got.mask, before);
}

/// A test world's picture and true mask.
fn fixture(name: &str, extension: &str) -> (image::RgbImage, image::GrayImage) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/testworlds");
    let open = |file: String| image::open(dir.join(file)).unwrap();
    (
        open(format!("{name}.{extension}")).into_rgb8(),
        open(format!("{name}_land.png")).into_luma8(),
    )
}

/// The first of the targets: 97% of the globe on Vesper and both Earths, and on
/// every test world 95% or else low confidence. `true` where the answer must be
/// trusted as well.
#[test]
fn the_test_worlds_are_right_or_unsure() {
    for (name, extension, least, trusted) in [
        ("vesper", "jpg", Some(0.97), true),
        ("earth-blue-marble", "jpg", Some(0.97), true),
        ("earth-natural-earth", "jpg", Some(0.97), false),
        ("synth-political", "png", None, true),
        ("synth-parchment", "jpg", None, false),
        ("synth-height", "png", None, false),
        ("synth-labelled", "png", None, false),
    ] {
        let (picture, truth) = fixture(name, extension);
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let got = detect(width, height, picture.as_raw());
        let share = right(&got.mask, width, height, |i| truth.as_raw()[i] > 127);
        if let Some(least) = least {
            assert!(share >= least, "{name}: {share}");
        }
        let confident = got.confidence >= CONFIDENT;
        assert!(share >= 0.95 || !confident, "{name}: {share} and confident");
        assert!(confident || !trusted, "{name}: {}", got.confidence);
    }
}
