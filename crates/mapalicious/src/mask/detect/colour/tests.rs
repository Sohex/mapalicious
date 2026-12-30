use super::*;

/// Oklab of the sRGB primaries, white, black and the middle grey, as published.
#[test]
fn colours_are_converted_to_oklab() {
    for (rgb, want) in [
        ([255, 0, 0], [0.627_955, 0.224_863, 0.125_846]),
        ([0, 255, 0], [0.866_440, -0.233_888, 0.179_498]),
        ([0, 0, 255], [0.452_014, -0.032_457, -0.311_528]),
        ([255, 255, 255], [1.0, 0.0, 0.0]),
        ([0, 0, 0], [0.0, 0.0, 0.0]),
        ([128, 128, 128], [0.599_871, 0.0, 0.0]),
    ] {
        let got = Lab::of(rgb);
        for (g, w) in got.0.iter().zip(want) {
            assert!((g - w).abs() < 1e-5, "{rgb:?}: {got:?}");
        }
    }
    // The linear part of the curve: 10 / 255 / 12.92, and its cube root.
    let dark = Lab::of([10, 10, 10]).0[0];
    assert!(
        (dark - (10.0 / 255.0 / 12.92_f64).cbrt()).abs() < 1e-7,
        "{dark}"
    );
}

#[test]
fn distance_and_chroma_are_euclidean() {
    let lab = Lab([0.5, 0.03, -0.04]);
    assert!((lab.chroma() - 0.05).abs() < 1e-15);
    assert!((lab.yellow() + 0.04).abs() < 1e-15);
    assert!((lab.distance(Lab([0.38, 0.0, 0.0])) - 0.13).abs() < 1e-15);
}

/// A colour of a lightness, chroma and hue in degrees.
fn lch(lightness: f64, chroma: f64, hue: f64) -> Lab {
    let (sin, cos) = hue.to_radians().sin_cos();
    Lab([lightness, chroma * cos, chroma * sin])
}

#[test]
fn a_colour_says_sea_land_or_nothing() {
    for (lab, want) in [
        (lch(0.5, 0.1, 250.0), SEA),
        (lch(0.5, 0.2, 191.0), SEA),
        (lch(0.5, 0.1, 299.0), SEA),
        (lch(0.5, 0.2, 189.0), LAND),
        (lch(0.5, 0.1, 301.0), LAND),
        (lch(0.5, 0.1, 90.0), LAND),
        // Barely blue, and not quite.
        (lch(0.5, 0.026, 270.0), SEA),
        (lch(0.5, 0.024, 270.0), LAND),
        // Grey.
        (lch(0.5, 0.019, 90.0), UNSURE),
        (lch(0.5, 0.021, 90.0), LAND),
        // Pale: light and faint at once.
        (lch(0.81, 0.044, 250.0), UNSURE),
        (lch(0.79, 0.044, 250.0), SEA),
        (lch(0.81, 0.046, 250.0), SEA),
        // Each limit itself is on the side that says something.
        (Lab([0.5, -0.05, -BLUE]), LAND),
        (Lab([PALE_LIGHTNESS, 0.0, -0.03]), SEA),
        (Lab([0.9, 0.0, -PALE_CHROMA]), SEA),
        (Lab([0.5, 0.0, CHROMA]), LAND),
    ] {
        assert_eq!(lab.class(false), want, "{lab:?}");
    }
}

/// A colour of a lightness, green to red and blue to yellow.
fn lab(lightness: f64, a: f64, b: f64) -> Lab {
    Lab([lightness, a, b])
}

#[test]
fn beside_a_teal_sea_teal_is_sea_and_muted_greens_do_not_say() {
    // What each says without a teal sea, and with one.
    for (colour, without, with) in [
        (lch(0.6, 0.1, 180.0), LAND, SEA),
        (lch(0.6, 0.1, 171.0), LAND, SEA),
        (lch(0.6, 0.1, 169.0), LAND, LAND),
        // Barely teal enough, and not quite.
        (lab(0.6, -0.061, 0.0), LAND, SEA),
        (lab(0.6, -0.06, 0.0), LAND, LAND),
        // Muted, from green to teal.
        (lch(0.6, 0.059, 180.0), LAND, UNSURE),
        (lch(0.6, 0.059, 131.0), LAND, UNSURE),
        (lch(0.6, 0.059, 129.0), LAND, LAND),
        (lch(0.6, 0.03, 214.0), LAND, UNSURE),
        (lch(0.6, 0.03, 216.0), LAND, LAND),
        (lch(0.6, 0.061, 150.0), LAND, LAND),
        (Lab([0.6, -MUTED_CHROMA, 0.0]), LAND, LAND),
        // Blue is sea, and grey nothing, either way.
        (lch(0.6, 0.1, 250.0), SEA, SEA),
        (lch(0.6, 0.019, 180.0), UNSURE, UNSURE),
    ] {
        assert_eq!(colour.class(false), without, "{colour:?}");
        assert_eq!(colour.class(true), with, "{colour:?}");
    }
}

#[test]
fn teal_is_a_sea_only_where_there_is_much_of_it_that_is_not_blue() {
    // A shallow teal, not blue, and a deep one that is.
    let (teal, deep, grey) = ([58, 189, 184], [1, 114, 124], [90, 90, 90]);
    let classes = |teals: usize, deeps: usize| {
        let mut rgb = vec![teal; teals];
        rgb.resize(teals + deeps, deep);
        rgb.resize(100, grey);
        let colours = Colours::new(&Grid::new(100, 1), &rgb);
        colours.classes(None)[0]
    };
    assert_eq!(classes(6, 0), SEA);
    assert_eq!(classes(5, 0), LAND);
    assert_eq!(classes(5, 90), LAND);
    assert_eq!(classes(6, 90), SEA);
}

#[test]
fn pixels_are_gathered_into_cells_by_area() {
    let grid = Grid::new(2, 3);
    // The first two, on a row of half the weight, share a cell with the third.
    let rgb = [
        [0, 0, 0],
        [200, 0, 0],
        [6, 6, 6],
        [200, 0, 0],
        [200, 0, 0],
        [200, 0, 0],
    ];
    let got = Colours::new(&grid, &rgb);
    assert_eq!(got.of, [0, 1, 0, 1, 1, 1]);
    let half = 1 << 19;
    assert_eq!(got.cells[0].area, 3 * half);
    assert_eq!(got.cells[1].area, 5 * half);
    // Two parts of 6 to one of 0.
    assert_eq!(got.cells[0].rgb, [4, 4, 4]);
    assert_eq!(got.cells[1].rgb, [200, 0, 0]);
    assert_eq!(got.cells[0].lab, Lab::of([4, 4, 4]));
    // Cells are 8 levels to a side.
    let got = Colours::new(&Grid::new(3, 1), &[[7, 7, 7], [8, 7, 7], [0, 0, 7]]);
    assert_eq!(got.of, [0, 1, 0]);
}

/// Colours with these cells: area and colour.
fn cells(list: &[(u64, Lab)]) -> Colours {
    let cells = list
        .iter()
        .map(|&(area, lab)| Cell {
            area,
            rgb: [0; 3],
            lab,
        })
        .collect();
    Colours {
        cells,
        of: (0..list.len()).map(|i| u16::try_from(i).unwrap()).collect(),
        teal_sea: false,
    }
}

#[test]
fn a_flat_sea_is_one_common_colour_that_is_most_of_the_blue() {
    let sea = lch(0.6, 0.1, 250.0);
    let near = Lab([0.611, sea.0[1], sea.0[2]]);
    let other = lch(0.4, 0.1, 250.0);
    let land = lch(0.6, 0.1, 100.0);
    let flat = |list: &[(u64, Lab)]| cells(list).flat_sea();
    // A quarter of the whole, and half of everything bluish.
    assert_eq!(
        flat(&[(25, sea), (25, other), (24, land), (26, land)]),
        None
    );
    assert_eq!(
        flat(&[(26, land), (25, sea), (25, other), (24, land)]),
        None
    );
    let most = [
        (26, sea),
        (25, other),
        (24, land),
        (23, lch(0.3, 0.1, 100.0)),
    ];
    assert_eq!(flat(&most), Some(sea));
    let dark = lch(0.3, 0.1, 100.0);
    let less = [
        (24, sea),
        (22, other),
        (23, land),
        (23, dark),
        (8, Lab([0.2, 0.0, 0.0])),
    ];
    assert_eq!(flat(&less), None);
    let split = [(30, sea), (29, other), (2, other), (29, land)];
    assert_eq!(flat(&split), None);
    // Near colours count with it, on both sides of the sum.
    let shades = [(20, sea), (19, near), (19, other), (19, land)];
    assert_eq!(flat(&shades), Some(sea));
    // A grey sea is flat; a yellow one is not.
    let grey = Lab([0.6, 0.0, 0.0]);
    assert_eq!(flat(&[(60, grey), (40, land)]), Some(grey));
    assert_eq!(flat(&[(60, land), (40, sea)]), None);
}

#[test]
fn beside_a_flat_sea_nothing_else_is_sea() {
    let sea = lch(0.6, 0.1, 250.0);
    let near = Lab([0.611, sea.0[1], sea.0[2]]);
    let colours = cells(&[
        (5, sea),
        (1, near),
        (1, lch(0.4, 0.1, 250.0)),
        (1, lch(0.6, 0.1, 100.0)),
        (1, Lab([0.3, 0.0, 0.0])),
    ]);
    let got = colours.classes(Some(&sea));
    assert_eq!(got, [SEA, SEA, UNSURE, LAND, UNSURE]);
    assert_eq!(colours.classes(None), [SEA, SEA, SEA, LAND, UNSURE]);
    // A flat sea need not be blue.
    let colours = cells(&[(5, Lab([0.6, 0.0, 0.0]))]);
    assert_eq!(colours.classes(Some(&Lab([0.6, 0.0, 0.0]))), [SEA]);
}

#[test]
fn like_colours_share_a_group() {
    let grey = |l| Lab([l, 0.0, 0.0]);
    let pair = |l| cells(&[(9, grey(0.5)), (2, grey(l))]).cluster();
    assert_eq!(pair(0.579), [0, 0]);
    assert_eq!(pair(0.581), [0, 1]);
    // Near two, it joins the nearer, whichever was first.
    let colours = cells(&[(1, grey(0.579)), (9, grey(0.5)), (2, grey(0.581))]);
    assert_eq!(colours.cluster(), [1, 0, 1]);
    // Twelve far apart make ten, the rarest joining the nearest.
    let list: Vec<_> = (0..12_u32)
        .map(|i| (100 - u64::from(i), grey(f64::from(i) * 0.1)))
        .collect();
    let got = cells(&list).cluster();
    assert_eq!(got, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 9]);
    assert_eq!(cells(&[]).cluster(), [] as [usize; 0]);
}

#[test]
fn a_group_has_its_colour_area_and_whether_it_is_mostly_land() {
    let grid = Grid::new(6, 1);
    let blue = [0, 0, 200];
    let red = [208, 0, 0];
    let rgb = [[200, 0, 0], red, blue, blue, red, red];
    let colours = Colours::new(&grid, &rgb);
    let (groups, of) = colours.groups(&grid, &[LAND, LAND, LAND, SEA, SEA, LAND]);
    assert_eq!(of, [0, 0, 1, 1, 0, 0]);
    assert_eq!(groups.len(), 2);
    // Three parts of 208 to one of 200.
    assert_eq!(groups[0].colour, [206, 0, 0]);
    assert_eq!(groups[1].colour, blue);
    assert!((groups[0].area - 2.0 / 3.0).abs() < 1e-15);
    assert!((groups[1].area - 1.0 / 3.0).abs() < 1e-15);
    // Three of four are land; one of two is not most.
    assert!(groups[0].land);
    assert!(!groups[1].land);
}
