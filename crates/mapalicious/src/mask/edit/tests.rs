use proptest::prelude::*;

use super::*;
use crate::{DetectOptions, Image, MaskError, detect_land};

/// A mask drawn in rows of `#` for land and `.` for sea.
fn drawn(rows: &[&str]) -> LandMask {
    let land: Vec<bool> = rows
        .iter()
        .flat_map(|r| r.chars().map(|c| c == '#'))
        .collect();
    LandMask::from_bools(rows[0].len(), rows.len(), &land).unwrap()
}

#[test]
fn a_region_flips_alone_round_the_back_and_over_the_poles() {
    // Two pieces of land in the middle rows: one that runs off the east edge
    // and on at the west, and one in the middle.
    let start = ["........", "##..#..#", "#...#...", "........"];
    let mut mask = drawn(&start);
    mask.flip_region(1, 7);
    assert_eq!(
        mask,
        drawn(&["........", "....#...", "....#...", "........"])
    );
    mask = drawn(&start);
    mask.flip_region(2, 4);
    assert_eq!(
        mask,
        drawn(&["........", "##.....#", "#.......", "........"])
    );
    // The sea is all one, and becomes land.
    mask = drawn(&start);
    mask.flip_region(0, 3);
    assert_eq!(mask, drawn(&["########"; 4]));
}

#[test]
fn all_of_an_end_row_meets_at_its_pole() {
    // Apart along the row, but both on the pole.
    let mut mask = drawn(&["#...#...", "........"]);
    mask.flip_region(0, 0);
    assert_eq!(mask, drawn(&["........", "........"]));
    let mut mask = drawn(&["........", "#...#..."]);
    mask.flip_region(1, 4);
    assert_eq!(mask, drawn(&["........", "........"]));
}

#[test]
#[should_panic(expected = "outside the mask")]
fn a_region_outside_is_not_read_from_the_next_row() {
    drawn(&["..", ".."]).flip_region(0, 2);
}

#[test]
#[should_panic(expected = "outside the mask")]
fn a_region_below_the_mask_is_refused() {
    drawn(&["..", ".."]).flip_region(2, 0);
}

#[test]
fn bits_and_greys_go_row_by_row() {
    // 40 wide, so that a row does not end with a word.
    let mut land = vec![false; 80];
    for at in [0, 31, 33, 40, 79] {
        land[at] = true;
    }
    let mask = LandMask::from_bools(40, 2, &land).unwrap();
    assert_eq!(mask.bits(), [1 | 1 << 31, 1 << 1 | 1 << 8, 1 << 15]);
    let grey = mask.grey();
    assert_eq!(grey.len(), 80);
    for (at, &level) in grey.iter().enumerate() {
        assert_eq!(level, if land[at] { 255 } else { 0 }, "{at}");
    }
}

#[test]
fn a_mask_picture_is_opaque_grey() {
    let white = [255, 255, 255, 255];
    let black = [0, 0, 0, 255];
    let of =
        |pixels: &[[u8; 4]]| LandMask::from_rgba_picture(pixels.len(), 1, pixels.as_flattened());
    assert_eq!(of(&[white, black]), Ok(drawn(&["#."])));
    assert_eq!(of(&[white, [0, 0, 0, 254]]), Err(NotAMask::Transparent));
    for colour in [[1, 0, 0, 255], [0, 1, 0, 255], [0, 0, 1, 255]] {
        assert_eq!(of(&[white, colour]), Err(NotAMask::Colour), "{colour:?}");
    }
    let dim = [9, 9, 9, 255];
    assert_eq!(
        of(&[dim, black]),
        Err(NotAMask::Greys(NotBlackAndWhite::Dim))
    );
    let size = |values| {
        NotAMask::Greys(NotBlackAndWhite::Size(MaskError::Size {
            width: 1,
            height: 1,
            values,
        }))
    };
    assert_eq!(LandMask::from_rgba_picture(1, 1, &[0; 5]), Err(size(1)));
    assert_eq!(LandMask::from_rgba_picture(1, 1, &[0; 3]), Err(size(0)));
    for (why, want) in [
        (NotAMask::Transparent, "transparent"),
        (NotAMask::Colour, "colour"),
        (size(1), "1 values"),
    ] {
        assert!(why.to_string().contains(want), "{why}");
    }
}

/// A sea with two islands of different colours, 256 by 128.
fn islands() -> Vec<u8> {
    let (sea, green, brown) = ([20, 60, 150], [70, 140, 50], [160, 110, 60]);
    (0..256 * 128)
        .flat_map(|i| {
            let (col, row) = (i % 256, i / 256);
            match (col, row) {
                (20..90, 30..90) => green,
                (150..220, 40..100) => brown,
                _ => sea,
            }
        })
        .collect()
}

#[test]
fn flipping_keeps_the_groups_in_step() {
    let rgb = islands();
    let image = Image::new(256, 128, &rgb).unwrap();
    let found = detect_land(&image, &DetectOptions::default());
    let land = |d: &Detection| d.groups.iter().map(|g| g.land).collect::<Vec<_>>();
    // Sea first, as the largest.
    assert_eq!(land(&found), [false, true, true]);
    assert!(found.mask.get(60, 50) && found.mask.get(70, 180) && !found.mask.get(5, 5));

    let mut inverted = found.clone();
    inverted.invert();
    assert_eq!(land(&inverted), [true, false, false]);
    assert!(!inverted.mask.get(60, 50) && inverted.mask.get(5, 5));

    // One island goes to sea, and its group with it.
    let mut flipped = found.clone();
    flipped.flip_region(60, 50);
    assert_eq!(land(&flipped).iter().filter(|&&l| l).count(), 1);
    assert!(!flipped.mask.get(60, 50) && flipped.mask.get(70, 180));
    // Flipping there again is no way back: the pixel is now one with the sea,
    // which touches the other island, so all of it becomes land.
    flipped.flip_region(60, 50);
    assert!((flipped.mask.land_fraction() - 1.0).abs() < 1e-12);
    assert_eq!(land(&flipped), [true, true, true]);
}

/// Half of a group, by area, is not most of it.
#[test]
fn a_group_half_land_is_sea() {
    let rgb = islands();
    let image = Image::new(256, 128, &rgb).unwrap();
    let mut found = detect_land(&image, &DetectOptions::default());
    // One group, over two pixels of a row, of which one is land.
    found.mask = drawn(&[".#"]);
    found.groups.truncate(1);
    found.group_of = vec![0, 0];
    found.recount();
    assert!(!found.groups[0].land);
    // Two thirds of another.
    found.mask = drawn(&[".##"]);
    found.group_of = vec![0, 0, 0];
    found.recount();
    assert!(found.groups[0].land);
}

proptest! {
    #[test]
    fn a_flip_changes_only_what_was_like_the_pixel(
        (width, land) in (1..20_usize).prop_flat_map(|w| {
            (Just(w), proptest::collection::vec(any::<bool>(), w * 5))
        }),
        at in any::<prop::sample::Index>(),
    ) {
        let mask = LandMask::from_bools(width, 5, &land).unwrap();
        let at = at.index(land.len());
        let (row, col) = (at / width, at % width);
        let mut got = mask.clone();
        got.flip_region(row, col);
        prop_assert_eq!(got.get(row, col), !mask.get(row, col));
        // Only what was like the pixel chosen has changed.
        for r in 0..5 {
            for c in 0..width {
                prop_assert!(got.get(r, c) == mask.get(r, c) || mask.get(r, c) == mask.get(row, col));
            }
        }
    }
}

#[test]
fn a_picture_is_grey_only_if_every_pixel_is() {
    assert_eq!(
        grey_levels([[0; 3], [65535; 3], [7; 3]]),
        Some(vec![0, 65535, 7])
    );
    for colour in [[1, 0, 0], [0, 1, 0], [0, 0, 1]] {
        assert_eq!(grey_levels([[0; 3], colour]), None, "{colour:?}");
    }
}

/// Levels are judged against the white given, and no alpha is no transparency.
#[test]
fn a_picture_of_sixteen_bits_is_a_mask_at_its_own_white() {
    let of = |levels: [u16; 2], alpha: &[u8]| {
        let colours = levels.map(|v| [v; 3]);
        LandMask::from_picture(2, 1, colours, alpha.iter().copied(), u16::MAX)
            .map(|mask| mask.grey())
    };
    assert_eq!(of([65535, 0], &[]), Ok(vec![255, 0]));
    assert_eq!(of([0, 65535], &[255, 255]), Ok(vec![0, 255]));
    assert_eq!(of([0, 65535], &[255, 254]), Err(NotAMask::Transparent));
    // White for 8 bits is nearly black for 16.
    assert_eq!(
        of([0, 255], &[]),
        Err(NotAMask::Greys(NotBlackAndWhite::Dim))
    );
}

#[test]
fn a_mask_comes_back_from_its_bits() {
    // Sides that do not come to whole words, and a length that does.
    for (width, height) in [(1, 1), (33, 3), (64, 2), (70, 5)] {
        let land: Vec<bool> = (0..width * height)
            .map(|i| i % 7 == 0 || i % 11 == 3)
            .collect();
        let mask = LandMask::from_bools(width, height, &land).unwrap();
        assert_eq!(LandMask::from_bits(width, height, &mask.bits()), Ok(mask));
    }
    for (width, height, words) in [
        (0, 4, 0),
        (4, 0, 0),
        (8, 8, 1),
        (8, 8, 3),
        (usize::MAX, 2, 1),
    ] {
        let want = MaskError::Size {
            width,
            height,
            values: words,
        };
        assert_eq!(
            LandMask::from_bits(width, height, &vec![0; words]),
            Err(want)
        );
    }
}
