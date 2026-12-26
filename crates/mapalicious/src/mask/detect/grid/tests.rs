use super::*;

const S: u8 = 0;
const L: u8 = 1;
const U: u8 = 2;

/// A grid and its values from rows of `.` for 0, `#` for 1 and `?` for 2.
fn drawn(rows: &[&str]) -> (Grid, Vec<u8>) {
    let values = rows
        .iter()
        .flat_map(|row| row.chars())
        .map(|c| match c {
            '.' => S,
            '#' => L,
            _ => U,
        })
        .collect();
    (Grid::new(rows[0].len(), rows.len()), values)
}

#[test]
fn a_row_weighs_as_the_cosine_of_its_latitude() {
    let grid = Grid::new(2, 3);
    let weights: Vec<u64> = (0..6).map(|i| grid.weight(i)).collect();
    let (half, one) = (1 << 19, 1 << 20);
    assert_eq!(weights, [half, half, one, one, half, half]);
    assert_eq!(grid.len(), 6);
    assert!((grid.part(one) - 0.25).abs() < 1e-15);
    assert!((grid.share(|i| i == 0 || i == 2) - 0.375).abs() < 1e-15);
}

#[test]
fn the_pixels_beside_one_wrap_east_and_west_only() {
    let grid = Grid::new(4, 3);
    let beside = |i| grid.beside(i).collect::<Vec<_>>();
    assert_eq!(beside(5), [6, 4, 1, 9]);
    assert_eq!(beside(0), [1, 3, 4]);
    assert_eq!(beside(11), [8, 10, 7]);
}

#[test]
fn regions_join_round_the_back_and_at_the_poles() {
    let (grid, values) = drawn(&["#...#.", "......", "#.##.#", "#..#..", "#...#."]);
    let regions = grid.regions(&values);
    let of = |row: usize, col: usize| regions.of[row * 6 + col];
    // The two on the north pole, and the two on the south.
    assert_eq!(of(0, 0), of(0, 4));
    assert_eq!(of(4, 0), of(4, 4));
    assert_ne!(of(0, 0), of(4, 0));
    // Round the back, and down from the south pole's.
    assert_eq!(of(2, 0), of(2, 5));
    assert_eq!(of(2, 0), of(4, 0));
    // Corner to corner does not join.
    assert_ne!(of(2, 3), of(1, 4));
    assert_eq!(of(2, 2), of(3, 3));
    assert_ne!(of(2, 2), of(2, 0));
    // All the rest is one sea.
    assert_eq!(of(0, 1), of(4, 5));
    assert_eq!(regions.areas.len(), 4);
    let land = regions.areas[of(2, 2) as usize];
    assert_eq!(land, 2 * grid.weight(12) + grid.weight(18));
}

fn cleared(rows: &[&str], reach: impl Fn(u8) -> usize) -> Vec<u8> {
    let (grid, values) = drawn(rows);
    grid.without_lines(&values, reach)
}

#[test]
fn a_line_goes_and_a_block_stays() {
    let line = ["...#........"; 6];
    assert_eq!(cleared(&line, |_| 1), [S; 72]);
    // As it is with no reach at all, and a block three wide with one.
    assert_eq!(cleared(&line, |_| 0), drawn(&line).1);
    let block = ["...###......"; 6];
    assert_eq!(cleared(&block, |_| 1), drawn(&block).1);
    // Across the antimeridian too.
    let round = ["##.........#"; 6];
    assert_eq!(cleared(&round, |_| 1), drawn(&round).1);
    // But two rows of it are no block.
    let mut short = ["............"; 6];
    short[2] = "...###......";
    short[3] = "...###......";
    assert_eq!(cleared(&short, |_| 1), [S; 72]);
}

#[test]
fn what_goes_is_shared_out_evenly_and_a_tie_goes_to_the_sea() {
    let rows = [".....?######"; 4];
    let got = cleared(&rows, |_| 1);
    assert_eq!(got, drawn(&["......######"; 4]).1);
}

#[test]
fn a_pixel_takes_what_most_round_it_are() {
    // Only the marked pixels go, and each has all its neighbours.
    let gone = |value| usize::from(value == U) * 99;
    let cases = [
        (["###", "#?.", "###"], L),
        (["...", ".?#", "..."], S),
        (["###", "#?.", "#.#"], S),
    ];
    for (rows, want) in cases {
        assert_eq!(cleared(&rows, gone)[4], want, "{rows:?}");
    }
    // One that has none waits for its neighbours.
    let rows = ["#####", "#???#", "#???#", "#???#", "#####"];
    assert_eq!(cleared(&rows, gone), [L; 25]);
}

#[test]
fn where_nothing_is_wide_enough_it_is_left_as_it_was() {
    let rows = [".#.#.#", "#.?.#.", ".#.#.#"];
    assert_eq!(cleared(&rows, |_| 1), drawn(&rows).1);
}

#[test]
fn a_square_is_checked_to_its_reach_round_the_back_and_up_to_the_ends() {
    let (grid, values) = drawn(&["#.......", "........", "........", ".......#"]);
    let uniform = |row: usize, col: usize, reach| grid.uniform_round(&values, row * 8 + col, reach);
    assert!(!uniform(1, 7, 1));
    assert!(uniform(1, 6, 1));
    assert!(!uniform(1, 6, 2));
    assert!(uniform(1, 2, 1));
    assert!(!uniform(2, 0, 1));
    assert!(uniform(2, 1, 1));
}
