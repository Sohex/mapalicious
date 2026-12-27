use super::*;

/// Evidence with nothing against it.
fn good() -> Evidence {
    Evidence {
        shape: 2.0,
        coloured: 0.9,
        sea: 0.6,
        ocean: 1.0,
        seam: 0.5,
        settled: Settled {
            unsure: 0.0,
            close: 0.0,
        },
        apart: 0.15,
        faint: 0.0,
        paints: 0.0,
    }
}

fn weigh(change: impl FnOnce(&mut Evidence)) -> (f64, Option<Doubt>) {
    let mut evidence = good();
    change(&mut evidence);
    evidence.weigh()
}

#[test]
fn a_ramp_runs_either_way_and_stops_at_its_ends() {
    for (value, none, full, want) in [
        (1.0, 1.0, 3.0, 0.0),
        (1.5, 1.0, 3.0, 0.25),
        (3.0, 1.0, 3.0, 1.0),
        (0.0, 1.0, 3.0, 0.0),
        (9.0, 1.0, 3.0, 1.0),
        (1.5, 3.0, 1.0, 0.75),
    ] {
        let got = ramp(value, none, full);
        assert!((got - want).abs() < 1e-15, "{value} {none} {full}: {got}");
    }
}

type Change = fn(&mut Evidence);

/// Each measure, half way down its mark.
#[test]
fn each_measure_marks_the_confidence_down_and_is_named() {
    assert_eq!(good().weigh(), (1.0, None));
    let cases: [(Doubt, Change); 12] = [
        (Doubt::Grey, |e| e.coloured = 0.1),
        (Doubt::Shape, |e| e.shape = 1.9),
        (Doubt::Shape, |e| e.shape = 2.1),
        (Doubt::NoSea, |e| e.sea = 0.03),
        (Doubt::NoLand, |e| e.sea = 0.98),
        (Doubt::Seam, |e| e.seam = 2.2),
        (Doubt::ScatteredSea, |e| e.ocean = 0.78),
        (Doubt::Colours, |e| e.settled.unsure = 0.13),
        (Doubt::Ice, |e| e.settled.close = 0.04),
        (Doubt::Alike, |e| e.apart = 0.05),
        (Doubt::FaintCoast, |e| e.faint = 0.14),
        (Doubt::Paints, |e| e.paints = 0.15),
    ];
    for (doubt, change) in cases {
        let (got, said) = weigh(change);
        assert!((got - 0.5).abs() < 1e-12, "{doubt:?}: {got}");
        assert_eq!(said, Some(doubt));
    }
}

#[test]
fn the_worst_mark_counts_and_one_that_cannot_be_taken_does_not() {
    let got = weigh(|e| {
        e.coloured = 0.1;
        e.ocean = 0.69;
        e.faint = 0.1;
    });
    assert_eq!(got.1, Some(Doubt::ScatteredSea));
    assert!((got.0 - 0.125).abs() < 1e-12, "{got:?}");
    let got = weigh(|e| {
        e.ocean = f64::NAN;
        e.apart = f64::NAN;
    });
    assert_eq!(got, (1.0, None));
}

#[test]
fn every_doubt_has_its_own_words() {
    let all = [
        Doubt::Grey,
        Doubt::Shape,
        Doubt::Seam,
        Doubt::NoSea,
        Doubt::NoLand,
        Doubt::ScatteredSea,
        Doubt::Colours,
        Doubt::Ice,
        Doubt::Alike,
        Doubt::FaintCoast,
        Doubt::Paints,
    ];
    let said: std::collections::BTreeSet<String> = all.iter().map(Doubt::to_string).collect();
    assert_eq!(said.len(), all.len());
    assert!(said.iter().all(|s| s.len() > 20));
}

const BLUE: [u8; 3] = [0, 0, 200];
const GREEN: [u8; 3] = [0, 150, 0];

/// A picture of one row repeated, of `width` columns coloured by `colour`.
fn striped(width: usize, height: usize, colour: impl Fn(usize) -> [u8; 3]) -> (Grid, Colours) {
    let grid = Grid::new(width, height);
    let rgb: Vec<_> = (0..grid.len()).map(|i| colour(i % width)).collect();
    let colours = Colours::new(&grid, &rgb);
    (grid, colours)
}

#[test]
fn the_seam_is_the_step_across_it_over_the_usual_one() {
    let halves = |a: [u8; 3], b: [u8; 3]| {
        let (grid, colours) = striped(64, 4, |col| if col < 32 { a } else { b });
        seam(&grid, &colours)
    };
    // Pixels three apart differ for three columns at each of the two edges.
    let got = halves([0, 0, 0], [255, 255, 255]);
    assert!((got - 64.0 / 6.0).abs() < 1e-6, "{got}");
    // Fainter steps are held against a floor.
    let got = halves([0, 0, 0], [16, 16, 16]);
    let step = Lab::of([16, 16, 16]).distance(Lab::of([0, 0, 0]));
    assert!((got - step / 0.02).abs() < 1e-9, "{got}");
    // An edge away from the seam shows nothing there, and a picture's last
    // column, where a grid line may be drawn, is passed over.
    let (grid, colours) = striped(64, 4, |col| if col < 16 { BLUE } else { GREEN });
    assert!(seam(&grid, &colours) < 11.0);
    let (grid, colours) = striped(64, 4, |col| if col == 63 { BLUE } else { GREEN });
    assert!(seam(&grid, &colours) < 1e-12);
    // Narrower than the reach across.
    let (grid, colours) = striped(1, 2, |_| BLUE);
    assert!(seam(&grid, &colours) < 1e-12);
}

use crate::mask::detect::colour::{Cell, Lab};

/// Land in the western half and sea in the eastern, 32 wide.
fn halves() -> Vec<u8> {
    (0..64).map(|i| u8::from(i % 32 < 16) * LAND).collect()
}

#[test]
fn a_coast_is_faint_where_the_colour_hardly_changes() {
    let coast = |west: [u8; 3], east: [u8; 3], classes: &[u8]| {
        let (grid, colours) = striped(32, 2, |col| if col < 16 { west } else { east });
        faint_coast(&grid, &colours, classes, &halves())
    };
    let sure = vec![LAND; 64];
    assert!(coast(GREEN, BLUE, &sure) < 1e-15);
    assert!((coast(BLUE, BLUE, &sure) - 1.0).abs() < 1e-15);
    assert!((coast(BLUE, [0, 0, 208], &sure) - 1.0).abs() < 1e-15);
    // One of the two coasts, the columns at 15 and 16, is faint.
    let (grid, colours) = striped(32, 2, |col| if col < 31 { BLUE } else { GREEN });
    let got = faint_coast(&grid, &colours, &sure, &halves());
    assert!((got - 0.5).abs() < 1e-15, "{got}");
    // Coasts beside an unsure pixel are left out, on whichever side.
    for unsure in [0, 31] {
        let mut classes = sure.clone();
        classes[unsure] = UNSURE;
        classes[unsure + 32] = UNSURE;
        let got = faint_coast(&grid, &colours, &classes, &halves());
        assert!((got - 1.0).abs() < 1e-15, "{unsure}: {got}");
    }
    assert!(faint_coast(&grid, &colours, &[UNSURE; 64], &halves()) < 1e-15);
}

#[test]
fn the_coast_is_compared_further_off_in_a_wider_picture() {
    // A step of nothing at the coast and all of it two pixels away.
    let (grid, colours) = striped(
        1024,
        2,
        |col| {
            if (2..510).contains(&col) { GREEN } else { BLUE }
        },
    );
    let classes = vec![LAND; grid.len()];
    let labels: Vec<u8> = (0..grid.len())
        .map(|i| u8::from(i % 1024 < 512) * LAND)
        .collect();
    assert!(faint_coast(&grid, &colours, &classes, &labels) < 1e-15);
}

/// The paints of a row of pixels, all of it labelled and classed sea but the
/// last `land`.
fn paints_of(row: &[([u8; 3], usize)], land: usize) -> f64 {
    let rgb: Vec<[u8; 3]> = row.iter().flat_map(|&(c, n)| vec![c; n]).collect();
    let grid = Grid::new(rgb.len(), 1);
    let colours = Colours::new(&grid, &rgb);
    let labels: Vec<u8> = (0..rgb.len())
        .map(|i| u8::from(i >= rgb.len() - land) * LAND)
        .collect();
    paints(&grid, &colours, &labels.clone(), &labels)
}

#[test]
fn a_painted_sea_of_unlike_paints_is_told() {
    let pale = [150, 200, 250];
    let near = [0, 0, 216];
    let got = paints_of(&[(BLUE, 600), (pale, 200), (GREEN, 200)], 200);
    assert!((got - 0.25).abs() < 1e-12, "{got}");
    // A like paint, or a very little of an unlike one, is nothing.
    assert!(paints_of(&[(BLUE, 600), (near, 200), (GREEN, 200)], 200) < 1e-15);
    assert!(paints_of(&[(BLUE, 795), (pale, 5), (GREEN, 200)], 200) < 1e-15);
    assert!(paints_of(&[(BLUE, 780), (pale, 20), (GREEN, 200)], 200) > 0.02);
    // All land.
    assert!(paints_of(&[(GREEN, 10)], 10) < 1e-15);
}

#[test]
fn a_picture_of_many_shades_is_not_painted() {
    // Twelve cells hold 12 of 14 equal parts, which is enough, and of 15.
    let shade = |i: u8| [i * 16, 0, 200];
    let row = |shades: u8| (0..shades).map(|i| (shade(i), 10)).collect::<Vec<_>>();
    assert!(paints_of(&row(14), 0) > 0.0);
    assert!(paints_of(&row(15), 0) < 1e-15);
}

#[test]
fn the_evidence_is_gathered_from_the_picture_and_the_labels() {
    // Land in the western half, with a lake, and sea in the eastern.
    let (grid, colours) = striped(32, 4, |col| if col < 16 { GREEN } else { BLUE });
    let mut labels: Vec<u8> = (0..128).map(|i| u8::from(i % 32 < 16) * LAND).collect();
    labels[36] = SEA;
    labels[68] = SEA;
    let settled = Settled {
        unsure: 0.1,
        close: 0.2,
    };
    let classes = vec![LAND; 128];
    let got = Evidence::gather((300, 100), &grid, &colours, &classes, &labels, settled);
    assert!((got.shape - 3.0).abs() < 1e-15);
    assert!((got.coloured - 1.0).abs() < 1e-15);
    let half = grid.share(|i| i % 32 >= 16);
    let lake = grid.share(|i| i == 36 || i == 68);
    assert!((got.sea - (half + lake)).abs() < 1e-12);
    assert!((got.ocean - half / (half + lake)).abs() < 1e-12);
    assert!((got.settled.unsure - 0.1).abs() < 1e-15);
    assert!((got.settled.close - 0.2).abs() < 1e-15);
    // All the land is green, and the sea blue but for the green lake.
    let (green, blue) = (Lab::of(GREEN).yellow(), Lab::of(BLUE).yellow());
    let want = green - (half * blue + lake * green) / (half + lake);
    assert!((got.apart - want).abs() < 1e-12, "{}", got.apart);
    assert!(got.paints < 1e-15);
}

/// A picture too wide for one column of skip: the columns compared are five
/// apart.
#[test]
fn the_reach_across_the_seam_goes_with_the_width() {
    // Stripes eight wide: five columns in eight differ from the one five on.
    let (grid, colours) = striped(1024, 2, |col| {
        if col / 8 % 2 == 0 {
            [0, 0, 0]
        } else {
            [255, 255, 255]
        }
    });
    let got = seam(&grid, &colours);
    assert!((got - 1.6).abs() < 1e-9, "{got}");
}

/// Cells of these areas and colours, one for each pixel of a row.
fn cells(list: &[(u64, Lab)]) -> (Grid, Colours) {
    let cells = list
        .iter()
        .map(|&(area, lab)| Cell {
            area,
            rgb: [0; 3],
            lab,
        })
        .collect();
    let of = (0..list.len()).map(|i| u16::try_from(i).unwrap()).collect();
    (
        Grid::new(list.len(), 1),
        Colours {
            cells,
            of,
            teal_sea: false,
        },
    )
}

#[test]
fn a_step_of_just_the_least_is_no_faint_coast() {
    let mut list = vec![(1, Lab([0.0, 0.0, 0.0])); 16];
    list.resize(32, (1, Lab([COAST_STEP, 0.0, 0.0])));
    let (grid, colours) = cells(&list);
    let labels: Vec<u8> = (0..32).map(|i| u8::from(i < 16) * LAND).collect();
    assert!(faint_coast(&grid, &colours, &[LAND; 32], &labels) < 1e-15);
}

/// A hundred pixels of one area each, all sea: these many of each colour, with
/// the areas of the cells as given.
fn limits(list: &[(usize, u64, Lab)]) -> f64 {
    let pixel = 1 << 20;
    let grid = Grid::new(100, 1);
    let cells = list
        .iter()
        .map(|&(_, area, lab)| Cell {
            area: area * pixel,
            rgb: [0; 3],
            lab,
        })
        .collect();
    let of = list
        .iter()
        .zip(0_u16..)
        .flat_map(|(&(n, ..), cell)| vec![cell; n])
        .collect();
    paints(
        &grid,
        &Colours {
            cells,
            of,
            teal_sea: false,
        },
        &[SEA; 100],
        &[SEA; 100],
    )
}

#[test]
fn the_limits_of_a_paint() {
    let main = Lab([0.0, 0.0, 0.0]);
    let far = Lab([0.5, 0.0, 0.0]);
    // Just painted enough.
    let mut list = vec![(50, 74, main), (50, 1, far)];
    list.extend([(0, 1, main); 10]);
    assert!((limits(&list) - 0.5).abs() < 1e-12);
    // Just the least area, and just the least apart.
    assert!(limits(&[(99, 99, main), (1, 1, far)]) < 1e-15);
    let near = Lab([PAINT_APART, 0.0, 0.0]);
    assert!(limits(&[(90, 90, main), (10, 10, near)]) < 1e-15);
}
