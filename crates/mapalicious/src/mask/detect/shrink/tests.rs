use super::*;

/// The red of each pixel of a picture shrunk from these reds.
fn reds(width: usize, height: usize, red: &[u8], widest: usize) -> (usize, usize, Vec<u8>) {
    let data: Vec<u8> = red.iter().flat_map(|&r| [r, r / 2, 255 - r]).collect();
    let got = shrink(&Image::new(width, height, &data).unwrap(), widest);
    for pixel in &got.rgb {
        assert!(pixel[2].abs_diff(255 - pixel[0]) <= 1, "{pixel:?}");
    }
    let red = got.rgb.iter().map(|p| p[0]).collect();
    (got.width, got.height, red)
}

#[test]
fn a_picture_no_wider_is_left_alone() {
    let red = [1, 2, 3, 4, 5, 6];
    for widest in [3, 4, 100] {
        assert_eq!(reds(3, 2, &red, widest), (3, 2, red.to_vec()));
    }
}

#[test]
fn halving_means_four_pixels_and_rounds_halves_up() {
    let red = [0, 2, 10, 20, 4, 6, 30, 40];
    assert_eq!(reds(4, 2, &red, 2), (2, 1, vec![3, 25]));
    assert_eq!(reds(2, 2, &[0, 1, 1, 0], 1).2, [1]);
}

#[test]
fn a_pixel_counts_by_how_much_of_it_is_covered() {
    // Three columns to two: each takes one and a half.
    let (width, height, red) = reds(3, 2, &[30, 60, 90, 30, 60, 90], 2);
    assert_eq!((width, height, red), (2, 1, vec![40, 80]));
    // And three rows to two.
    let (width, height, red) = reds(6, 3, &[[30; 6], [60; 6], [90; 6]].concat(), 4);
    assert_eq!((width, height), (4, 2));
    assert_eq!(red, [[40; 4], [80; 4]].concat());
}

#[test]
fn the_height_is_the_nearest_and_never_none() {
    assert_eq!(reds(10, 4, &[7; 40], 4).1, 2);
    assert_eq!(reds(10, 3, &[7; 30], 4).1, 1);
    assert_eq!(reds(10, 1, &[7; 10], 4), (4, 1, vec![7; 4]));
}
