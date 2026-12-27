use super::*;
use crate::mask::detect::colour::Colours;

#[test]
fn reaches_go_with_the_width() {
    for (reach, width, want) in [
        (2, 2048, 2),
        (2, 1024, 1),
        (2, 100, 1),
        (6, 1024, 3),
        (6, 1500, 4),
        (24, 1024, 12),
    ] {
        assert_eq!(scaled(reach, width), want, "{reach} {width}");
    }
    let photographed = line_reach(2048, false);
    assert_eq!([SEA, LAND, UNSURE].map(photographed), [1, 1, 2]);
    let drawn = line_reach(2048, true);
    assert_eq!([SEA, LAND, UNSURE].map(drawn), [2, 2, 2]);
}

#[test]
fn walking_wraps_east_and_west_and_stops_at_the_ends() {
    let grid = Grid::new(5, 4);
    for (from, way, steps, want) in [
        (7, 0, 2, 9),
        (7, 0, 4, 6),
        (7, 1, 2, 5),
        (7, 1, 3, 9),
        (7, 1, 12, 5),
        (12, 2, 1, 7),
        (12, 2, 9, 2),
        (7, 3, 1, 12),
        (7, 3, 9, 17),
        (7, 3, 0, 7),
    ] {
        assert_eq!(walk(&grid, from, way, steps), want, "{from} {way} {steps}");
    }
    let got: Vec<_> = ways(&grid, 2).collect();
    assert_eq!(got, [(0, 3), (1, 1), (3, 7)]);
    let got: Vec<_> = ways(&grid, 17).collect();
    assert_eq!(got, [(0, 18), (1, 16), (2, 12)]);
}

fn border(sea: f64, land: f64, ratio: f64) -> Border {
    Border {
        sea,
        land,
        step: ratio * 0.4 * sea,
        far: 0.4 * sea,
    }
}

#[test]
fn an_unsure_region_is_judged_by_what_it_borders() {
    let large = 0.1;
    for (border, want) in [
        // Soft and hard edges at sea, well clear of the line.
        (border(10.0, 10.0, 0.4), (SEA, false)),
        (border(10.0, 10.0, 0.9), (LAND, false)),
        // Too little of the border at sea, and nearly so.
        (border(1.0, 9.0, 0.2), (LAND, false)),
        (border(3.0, 7.0, 0.2), (SEA, true)),
        (border(2.0, 8.0, 0.2), (LAND, true)),
        (border(2.5, 7.5, 0.2), (LAND, true)),
        (border(4.0, 6.0, 0.2), (SEA, false)),
        // Nearly too hard an edge, and nearly soft enough.
        (border(10.0, 10.0, 0.6), (SEA, true)),
        (border(10.0, 10.0, 0.7), (LAND, true)),
        (border(10.0, 10.0, 0.49), (SEA, false)),
        (border(10.0, 10.0, 0.81), (LAND, false)),
        // Nothing but land round it, or nothing at all.
        (border(0.0, 5.0, 0.0), (LAND, false)),
        (Border::default(), (LAND, false)),
    ] {
        assert_eq!(verdict(border, large, false), want, "{border:?}");
    }
}

#[test]
fn a_step_too_small_to_be_an_edge_is_soft() {
    let faint = |step| Border {
        sea: 10.0,
        land: 0.0,
        step,
        far: 0.0,
    };
    assert_eq!(verdict(faint(0.29), 0.1, false).0, SEA);
    assert_eq!(verdict(faint(0.31), 0.1, false).0, LAND);
}

#[test]
fn something_small_and_alone_in_the_sea_is_sea_however_hard() {
    let hard = |land| border(10.0, land, 1.0);
    assert_eq!(verdict(hard(0.0), 0.0049, false), (SEA, false));
    assert_eq!(verdict(hard(0.2), 0.0049, false), (SEA, false));
    assert_eq!(verdict(hard(0.21), 0.0049, false).0, LAND);
    assert_eq!(verdict(hard(0.0), 0.0051, false).0, LAND);
}

#[test]
fn each_limit_of_a_verdict_is_itself_outside_it() {
    let soft = |sea: f64, land: f64| border(sea, land, 0.2);
    // Just small enough to be lettering.
    assert_eq!(verdict(border(10.0, 0.0, 1.0), LABEL, false).0, LAND);
    // Just too hard a step, with no far one to hold it against.
    let step = Border {
        sea: 10.0,
        land: 0.0,
        step: FAINT * 10.0,
        far: 0.0,
    };
    assert_eq!(verdict(step, 0.1, false).0, LAND);
    // Just far enough from too little sea not to be close.
    let sea = SEA_BORDER - CLOSE_SHARE;
    assert_eq!(verdict(soft(sea, 1.0 - sea), 0.1, false), (LAND, false));
}

/// Sea up to column 500, unsure to column 700 and land beyond, painted blue up
/// to column `turns` and white from there.
fn edge(turns: usize) -> u8 {
    let grid = Grid::new(1024, 1);
    let rgb: Vec<_> = (0..1024)
        .map(|col| if col < turns { BLUE } else { WHITE })
        .collect();
    let mut labels: Vec<u8> = (0..1024)
        .map(|col| match col {
            0..500 => SEA,
            500..700 => UNSURE,
            _ => LAND,
        })
        .collect();
    settle(&grid, &mut labels, &Colours::new(&grid, &rgb));
    labels[600]
}

#[test]
fn the_near_step_reaches_three_pixels_each_side_of_the_edge_of_a_small_picture() {
    // A change of colour just past the reach, inside the region and out of it,
    // leaves the edge soft; one just within makes it hard.
    assert_eq!(edge(503), SEA);
    assert_eq!(edge(497), SEA);
    assert_eq!(edge(502), LAND);
    assert_eq!(edge(498), LAND);
}

const BLUE: [u8; 3] = [0, 0, 200];
const WHITE: [u8; 3] = [250, 250, 250];

/// Columns of a sea that turns white from column 400 over `over` columns, and
/// back again from column 700. The white is unsure.
fn floe(over: usize) -> (Grid, Vec<[u8; 3]>, Vec<u8>) {
    let grid = Grid::new(1024, 4);
    #[allow(clippy::cast_possible_truncation, reason = "a mix of bytes")]
    let colour = |col: usize| {
        let into = (col.saturating_sub(400)).min(700_usize.saturating_sub(col));
        let white = (into * 100 / over).min(100);
        [0, 1, 2].map(|k| {
            let (from, to) = (usize::from(BLUE[k]), usize::from(WHITE[k]));
            ((from * (100 - white) + to * white) / 100) as u8
        })
    };
    let rgb = (0..grid.len()).map(|i| colour(i % 1024)).collect();
    let labels = (0..grid.len())
        .map(|i| {
            let col = i % 1024;
            let half = over / 2;
            u8::from(col > 400 + half && col < 700 - half) * UNSURE
        })
        .collect();
    (grid, rgb, labels)
}

#[test]
fn sea_ice_fades_into_the_sea_and_land_ice_does_not() {
    for (over, want) in [(1, LAND), (80, SEA)] {
        let (grid, rgb, mut labels) = floe(over);
        let colours = Colours::new(&grid, &rgb);
        let close = settle(&grid, &mut labels, &colours);
        assert!(close.abs() < 1e-15, "{over}: {close}");
        assert_eq!(labels[500], want, "{over}");
        assert!(!labels.contains(&UNSURE));
        assert_eq!(labels[100], SEA);
    }
}

#[test]
fn a_verdict_that_was_close_is_counted_by_its_area() {
    let (grid, rgb, mut labels) = floe(1);
    // Land all along the floe's eastern edge and two islets in it: under a
    // quarter of its border at sea.
    for row in labels.chunks_mut(1024) {
        row[660..].fill(LAND);
    }
    labels[1024 + 500] = LAND;
    labels[1024 + 550] = LAND;
    let white = grid.share(|i| labels[i] == UNSURE);
    let colours = Colours::new(&grid, &rgb);
    let close = settle(&grid, &mut labels, &colours);
    assert!((close - white).abs() < 1e-12, "{close} {white}");
}

/// A sea 128 by 64 with land in these rows and columns.
fn land(blocks: &[(std::ops::Range<usize>, std::ops::Range<usize>)]) -> (Grid, Vec<u8>) {
    let grid = Grid::new(128, 64);
    let mut labels = vec![SEA; grid.len()];
    for (rows, cols) in blocks {
        for row in rows.clone() {
            for col in cols.clone() {
                labels[row * 128 + col % 128] = LAND;
            }
        }
    }
    (grid, labels)
}

fn boxes(blocks: &[(std::ops::Range<usize>, std::ops::Range<usize>)]) -> bool {
    let (grid, mut labels) = land(blocks);
    let before = labels.clone();
    clear_boxes(&grid, &mut labels);
    assert!(labels == before || !labels.contains(&LAND));
    labels != before
}

#[test]
fn an_upright_rectangle_of_land_is_a_drawn_box() {
    assert!(boxes(&[(20..30, 40..60)]));
    // Round the back, two a side, and nearly full.
    assert!(boxes(&[(20..30, 120..140)]));
    assert!(boxes(&[(20..22, 40..42)]));
    assert!(boxes(&[(20..30, 40..49), (20..29, 49..50)]));
    // Too thin, too narrow, too much missing, or all the way round.
    assert!(!boxes(&[(20..21, 40..60)]));
    assert!(!boxes(&[(20..30, 40..41)]));
    assert!(!boxes(&[(20..30, 40..48), (20..24, 48..50)]));
    assert!(!boxes(&[(50..64, 0..128)]));
    // Too much of the globe to be a key: this is a tenth and more.
    assert!(!boxes(&[(20..44, 0..24)]));
    assert!(boxes(&[(20..44, 0..20)]));
    // Sea that fills a rectangle is left as it is.
    let (grid, mut labels) = land(&[(0..64, 0..128)]);
    for row in 20..30 {
        labels[row * 128 + 40..row * 128 + 60].fill(SEA);
    }
    let before = labels.clone();
    clear_boxes(&grid, &mut labels);
    assert_eq!(labels, before);
}

#[test]
fn specks_of_either_kind_go() {
    // 512 by 256: a pixel on the equator is 1.2e-5 of the globe.
    let grid = Grid::new(512, 256);
    let mut labels = vec![SEA; grid.len()];
    let at = |row: usize, col: usize| row * 512 + col;
    labels[at(128, 10)] = LAND;
    for col in 100..102 {
        labels[at(128, col)] = LAND;
    }
    for row in 100..150 {
        labels[at(row, 200)..at(row, 300)].fill(LAND);
    }
    labels[at(128, 250)] = SEA;
    labels[at(128, 260)..at(128, 262)].fill(SEA);
    clear_specks(&grid, &mut labels);
    assert_eq!(labels[at(128, 10)], SEA);
    assert_eq!(labels[at(128, 100)], LAND);
    assert_eq!(labels[at(128, 250)], LAND);
    assert_eq!(labels[at(128, 260)], SEA);
}

#[test]
fn a_box_a_speck_and_a_lake_of_just_the_limit_are_none() {
    // A tenth of the globe.
    let grid = Grid::new(10, 1);
    let mut labels = vec![SEA; 10];
    labels[4] = LAND;
    clear_boxes(&grid, &mut labels);
    assert_eq!(labels[4], LAND);
    // One pixel of the middle row of three is half of one in the width.
    let grid = Grid::new(25_000, 3);
    let mut labels = vec![SEA; grid.len()];
    labels[25_000 + 100] = LAND;
    assert!((grid.part(grid.weight(25_100)) - SPECK).abs() < 1e-20);
    clear_specks(&grid, &mut labels);
    assert_eq!(labels[25_000 + 100], LAND);
    let grid = Grid::new(2500, 3);
    let mut labels = vec![LAND; grid.len()];
    labels[2600..2603].fill(SEA);
    labels[3000..3010].fill(SEA);
    assert!((grid.part(3 * grid.weight(2600)) - LAKE).abs() < 1e-20);
    fill_lakes(&grid, &mut labels);
    assert_eq!(labels[2600], SEA);
}

#[test]
fn small_water_is_given_to_the_land_but_never_the_sea() {
    // 512 by 256: 6e-4 of the globe is some 50 pixels on the equator.
    let grid = Grid::new(512, 256);
    let at = |row: usize, col: usize| row * 512 + col;
    let mut labels = vec![LAND; grid.len()];
    for row in 100..110 {
        labels[at(row, 0)..at(row, 20)].fill(SEA);
    }
    labels[at(128, 100)..at(128, 140)].fill(SEA);
    for row in 140..143 {
        labels[at(row, 100)..at(row, 120)].fill(SEA);
    }
    fill_lakes(&grid, &mut labels);
    assert_eq!(labels[at(105, 5)], SEA);
    assert_eq!(labels[at(128, 100)], LAND);
    assert_eq!(labels[at(141, 100)], SEA);

    // The only water, however small, is the sea.
    let mut labels = vec![LAND; grid.len()];
    labels[at(128, 100)..at(128, 110)].fill(SEA);
    fill_lakes(&grid, &mut labels);
    assert_eq!(labels[at(128, 100)], SEA);
    let mut all = vec![LAND; grid.len()];
    fill_lakes(&grid, &mut all);
    assert!(!all.contains(&SEA));
}

/// Sea 102 by 51, where lettering is up to two pixels thick, with `rows` by
/// `cols` marked round the equator. Sixteen or so pixels there are as much as
/// lettering covers.
fn marked(rows: usize, cols: usize) -> (Grid, Vec<bool>) {
    let grid = Grid::new(102, 51);
    let marked = (0..grid.len())
        .map(|i| (24..24 + rows).contains(&(i / 102)) && (10..10 + cols).contains(&(i % 102)))
        .collect();
    (grid, marked)
}

#[test]
fn a_small_thing_thicker_than_lettering_is_judged_by_its_edge() {
    for (rows, cols, want) in [(3, 3, LAND), (2, 4, SEA), (4, 2, SEA)] {
        let (grid, white) = marked(rows, cols);
        let rgb: Vec<_> = white
            .iter()
            .map(|&w| if w { WHITE } else { BLUE })
            .collect();
        let mut labels: Vec<u8> = white.iter().map(|&w| u8::from(w) * UNSURE).collect();
        let colours = Colours::new(&grid, &rgb);
        settle(&grid, &mut labels, &colours);
        assert_eq!(labels[24 * 102 + 10], want, "{rows} by {cols}");
    }
}

#[test]
fn ice_is_what_is_pale_along_the_sea_and_no_lettering() {
    // Thick enough, too thin, and thin but more than any lettering covers.
    for (rows, cols, want) in [(3, 3, true), (2, 4, false), (2, 30, true)] {
        let (grid, pale) = marked(rows, cols);
        let sea = vec![SEA; grid.len()];
        let got = ice(&grid, &pale, &sea);
        let want: Vec<bool> = pale.iter().map(|&p| p && want).collect();
        assert_eq!(got, want, "{rows} by {cols}");
        // With land all round it is no ice.
        let land = vec![LAND; grid.len()];
        assert!(
            !ice(&grid, &pale, &land).contains(&true),
            "{rows} by {cols}"
        );
    }
}

#[test]
fn ice_runs_for_more_than_a_quarter_of_its_border_along_the_sea() {
    // Two by two in the middle of four rows, which weigh alike: eight edges.
    let grid = Grid::new(16, 4);
    let block = [16 + 4, 16 + 5, 32 + 4, 32 + 5];
    let pale: Vec<bool> = (0..grid.len()).map(|i| block.contains(&i)).collect();
    let round = [4, 5, 16 + 3, 16 + 6, 32 + 3, 32 + 6, 48 + 4, 48 + 5];
    for (seas, want) in [(2, false), (3, true)] {
        let mut labels = vec![LAND; grid.len()];
        for &at in &round[..seas] {
            labels[at] = SEA;
        }
        assert_eq!(ice(&grid, &pale, &labels)[16 + 4], want, "{seas}");
    }
}

#[test]
fn near_is_whether_the_square_round_a_pixel_has_any() {
    let grid = Grid::new(11, 7);
    let of: Vec<bool> = (0..grid.len()).map(|i| [0, 26, 75].contains(&i)).collect();
    for reach in [0, 1, 2, 5, 9] {
        let want: Vec<bool> = (0..grid.len())
            .map(|i| {
                (0..grid.len()).filter(|&j| of[j]).any(|j| {
                    let across = (i % 11).abs_diff(j % 11);
                    (i / 11).abs_diff(j / 11) <= reach && across.min(11 - across) <= reach
                })
            })
            .collect();
        assert_eq!(grid.near(&of, reach), want, "{reach}");
    }
}

const DEEP: [u8; 3] = [30, 80, 150];
const TEAL: [u8; 3] = [60, 185, 158];
const GRASS: [u8; 3] = [80, 130, 60];
const SAND: [u8; 3] = [190, 160, 100];

type Stripe = (usize, [u8; 3], [u8; 3]);

fn flat(width: usize, colour: [u8; 3]) -> Stripe {
    (width, colour, colour)
}

/// Whether teal is water in a picture made of these stripes, each a width and
/// the colours it runs from and to.
fn water(stripes: &[Stripe]) -> bool {
    let width = stripes.iter().map(|s| s.0).sum();
    let grid = Grid::new(width, 4);
    let row: Vec<[u8; 3]> = stripes
        .iter()
        .flat_map(|&(width, from, to)| {
            #[allow(clippy::cast_possible_truncation, reason = "a mix of bytes")]
            (0..width).map(move |i| {
                [0, 1, 2].map(|k| {
                    let (from, to) = (usize::from(from[k]), usize::from(to[k]));
                    ((from * (width - i) + to * i) / width) as u8
                })
            })
        })
        .collect();
    let rgb: Vec<_> = row.iter().copied().cycle().take(grid.len()).collect();
    teal_is_water(&grid, &Colours::new(&grid, &rgb))
}

/// A blue sea that fades to teal over a few pixels, as much teal as `past`
/// beyond that, and grass.
fn coast(fade: usize, past: usize) -> [Stripe; 4] {
    [
        flat(400, DEEP),
        (fade, DEEP, TEAL),
        flat(past, TEAL),
        flat(624 - fade - past, GRASS),
    ]
}

#[test]
fn shallows_fade_into_a_blue_sea_and_teal_land_does_not() {
    assert!(water(&coast(16, 8)));
    // A hard coast on the blue.
    assert!(!water(&coast(1, 23)));
    // As many soft edges on the blue as hard are too few, and two to one are
    // enough.
    let soft = [(16, DEEP, TEAL), flat(8, TEAL), flat(100, GRASS)];
    let hard = [flat(24, TEAL), flat(100, GRASS)];
    let blue = flat(100, DEEP);
    let half = [&[blue][..], &soft, &[blue], &hard, &[flat(576, DEEP)]].concat();
    assert!(!water(&half));
    let most = [
        &[blue][..],
        &soft,
        &[blue],
        &soft,
        &[blue],
        &hard,
        &[flat(352, DEEP)],
    ]
    .concat();
    assert!(water(&most));
}

#[test]
fn shallows_lie_by_the_blue() {
    // The shallows are 16 pixels here, and the fade is 16 wide, of which the
    // far end is teal.
    assert!(water(&coast(16, 8)));
    assert!(!water(&coast(16, 40)));
}

#[test]
fn teal_that_shades_into_land_is_land() {
    let fade = (16, DEEP, TEAL);
    let shade = (80, TEAL, GRASS);
    let one = [
        flat(400, DEEP),
        fade,
        flat(4, TEAL),
        shade,
        flat(524, GRASS),
    ];
    assert!(!water(&one));
    // And with no blue sea at all.
    let back = (80, GRASS, TEAL);
    let sea = flat(600, TEAL);
    assert!(!water(&[
        sea,
        shade,
        flat(132, GRASS),
        flat(132, SAND),
        back
    ]));
}

#[test]
fn with_no_blue_sea_teal_is_water_where_it_is_the_ocean_and_the_rest_is_land() {
    let teal = flat(600, TEAL);
    assert!(water(&[teal, flat(212, GRASS), flat(212, SAND)]));
    // Land all of one kind of colour may as well be the sea.
    assert!(!water(&[teal, flat(424, GRASS)]));
    assert!(!water(&[teal, flat(424, SAND)]));
    // A little of a second kind, and not quite enough.
    assert!(water(&[teal, flat(381, GRASS), flat(43, SAND)]));
    assert!(!water(&[teal, flat(382, GRASS), flat(42, SAND)]));
    assert!(water(&[teal, flat(43, GRASS), flat(381, SAND)]));
    assert!(!water(&[teal, flat(42, GRASS), flat(382, SAND)]));
    // Teal that is not the largest thing is not the ocean.
    let land = |teal: usize| {
        let rest = 1024 - teal;
        [
            flat(teal, TEAL),
            flat(rest / 2, GRASS),
            flat(rest - rest / 2, SAND),
        ]
    };
    assert!(water(&land(512)));
    assert!(!water(&land(511)));
}

#[test]
fn a_little_blue_is_no_blue_sea() {
    // Teal with hard coasts to the blue and the land: with a blue sea it would
    // have to be shallows. A fiftieth of the globe in blue makes one.
    for (blue, want) in [(19, true), (20, false)] {
        let stripes = [
            flat(blue, DEEP),
            flat(600, TEAL),
            flat(200 - blue, GRASS),
            flat(200, SAND),
        ];
        assert_eq!(water(&stripes), want, "{blue}");
    }
}

/// A teal blue enough to be water, and too near teal to say where the sea is.
const BARELY: [u8; 3] = [40, 160, 170];

#[test]
fn a_fade_counts_only_into_water_that_is_clearly_blue() {
    // One soft coast on a deep blue, and two on a barely blue one: a hard coast
    // on the deep blue is all that says anything of the latter.
    let grass = flat(100, GRASS);
    let mottle = [flat(8, TEAL), (16, TEAL, BARELY), flat(40, BARELY), grass];
    let hard = [flat(100, DEEP), flat(24, TEAL), grass];
    let stripes = [&hard[..], &mottle, &mottle, &[flat(548, DEEP)]].concat();
    assert!(!water(&stripes));
}

#[test]
fn the_water_beyond_a_coast_is_looked_at_a_far_reach_out() {
    // At 512 wide a coast is compared 3 pixels out, and again 12 rather than
    // the 6 of its width. A soft fade on each side of some teal, and a hard
    // coast on each side of more, on a barely blue water that is clearly blue
    // only in one column each side. Where that is the column looked at, the hard
    // coasts count and leave too few soft.
    let clear: [u8; 3] = [60, 170, 195];
    for (before, want) in [(11, false), (8, true), (5, true), (13, true)] {
        let stripes = [
            flat(100, DEEP),
            (20, DEEP, TEAL),
            flat(4, TEAL),
            (20, TEAL, DEEP),
            flat(100, DEEP),
            flat(16, BARELY),
            flat(1, clear),
            flat(before, BARELY),
            flat(16, TEAL),
            flat(before, BARELY),
            flat(1, clear),
            flat(16, BARELY),
        ];
        let used: usize = stripes.iter().map(|s| s.0).sum();
        let stripes = [&stripes[..], &[flat(512 - used, DEEP)]].concat();
        assert_eq!(water(&stripes), want, "{before}");
    }
}

#[test]
fn teal_may_shade_into_land_along_three_fifths_of_their_edge() {
    // Five stretches of teal with no blue: ten edges on land.
    let teal = flat(100, TEAL);
    let shading = [(40, TEAL, GRASS), flat(20, GRASS), (40, GRASS, TEAL)];
    let (grass, sand) = (flat(100, GRASS), flat(100, SAND));
    let mut stripes = Vec::new();
    for _ in 0..3 {
        stripes.push(teal);
        stripes.extend(shading);
    }
    stripes.extend([teal, grass, teal, sand]);
    assert!(water(&stripes));
}
