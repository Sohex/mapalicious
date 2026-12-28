//! What is drawn over the picture: the graticule and the outline, and what they
//! need to know about a sample's neighbours.

pub(crate) const BACKGROUND_HALO: [f64; 3] = [6.0, 10.0, 16.0];
const WHITE: [f64; 3] = [255.0, 255.0, 255.0];
pub(crate) const OUTLINE: [f64; 3] = [196.0, 204.0, 214.0];
/// How much of a sample on the edge of the map the outline covers.
pub(crate) const OUTLINE_ALPHA: f64 = 0.55;
/// How near the edge of the map, in output pixels, the graticule stops.
pub(crate) const CLEARANCE: usize = 2;

/// A step between neighbouring samples this many times the next one along is a
/// cut. A continuous map changes its scale gradually, a cut does not, and the
/// ratio does not depend on the size of the picture.
const CUT_RATIO: f64 = 4.0;
/// Chords no longer than this, 2^-20 or about a millionth, are rounding noise
/// and never a cut.
const CUT_FLOOR: f64 = 1.0 / 1_048_576.0;

/// Maps from this many pixels wide up have lines of full width.
pub(crate) const FULL_LINES: f64 = 1000.0;

/// One stroke of the graticule, over every line of latitude or of longitude.
#[derive(Clone, Copy)]
pub(crate) struct Layer {
    /// Meridians rather than parallels.
    pub meridians: bool,
    /// Degrees between its lines, or `None` for the graticule's spacing.
    pub spacing: Option<f64>,
    /// In output pixels, on a map of full width.
    pub half_width: f64,
    pub colour: [f64; 3],
    pub alpha: f64,
}

const fn layer(
    meridians: bool,
    spacing: Option<f64>,
    half_width: f64,
    colour: [f64; 3],
    alpha: f64,
) -> Layer {
    Layer {
        meridians,
        spacing,
        half_width,
        colour,
        alpha,
    }
}

/// The strokes in the order they are drawn: a dark halo under a light line, then
/// the equator, prime meridian and antimeridian heavier.
pub(crate) const LINES: [Layer; 6] = [
    layer(false, None, 1.7, BACKGROUND_HALO, 0.32),
    layer(true, None, 1.7, BACKGROUND_HALO, 0.32),
    layer(false, None, 0.65, WHITE, 0.60),
    layer(true, None, 0.65, WHITE, 0.60),
    layer(false, Some(180.0), 0.95, WHITE, 0.80),
    layer(true, Some(180.0), 0.95, WHITE, 0.80),
];

/// How much narrower the lines of a map `width` pixels wide are. They thin as
/// the square root of the width, so that a small map is not all graticule and
/// yet its lines do not fade away.
#[allow(clippy::cast_precision_loss, reason = "an output's width")]
pub(super) fn line_scale(width: usize) -> f64 {
    (width as f64 / FULL_LINES).min(1.0).sqrt()
}

/// `under` covered by `alpha` of `over`.
fn blend(under: [f64; 3], over: [f64; 3], alpha: f64) -> [f64; 3] {
    std::array::from_fn(|i| under[i] * (1.0 - alpha) + over[i] * alpha)
}

/// Replaces each nonzero entry of a row-major grid with its city-block distance
/// to the nearest zero, saturating at 255. Outside the grid counts as nonzero.
///
/// So a sample survives `n` erosions by the four-neighbour cross exactly when
/// its distance is more than `n`.
pub(super) fn distance_to_zero(grid: &mut [u8], width: usize) {
    let nearer = |grid: &mut [u8], at: usize, from: usize| {
        grid[at] = grid[at].min(grid[from].saturating_add(1));
    };
    for at in 0..grid.len() {
        if at >= width {
            nearer(grid, at, at - width);
        }
        if at % width > 0 {
            nearer(grid, at, at - 1);
        }
    }
    for at in (0..grid.len()).rev() {
        if at + width < grid.len() {
            nearer(grid, at, at + width);
        }
        if at % width + 1 < width {
            nearer(grid, at, at + 1);
        }
    }
}

/// The change in `value` around index `i` of `0..len`, and how many samples it
/// is over: a central difference, one-sided at the ends, and no change if there
/// is only one sample.
#[allow(clippy::cast_precision_loss, reason = "0, 1 or 2")]
fn difference(value: impl Fn(usize) -> f64, i: usize, len: usize) -> (f64, f64) {
    let (low, high) = (i.saturating_sub(1), (i + 1).min(len - 1));
    (value(high) - value(low), (high - low).max(1) as f64)
}

/// Whether, of the steps from `i` to its two neighbours along a line of `len`
/// unit vectors, one is far longer than the other. At the ends the two steps
/// next to it are compared instead, and fewer than three samples cannot tell.
fn uneven(at: impl Fn(usize) -> [f32; 3], i: usize, len: usize) -> bool {
    if len < 3 {
        return false;
    }
    let middle = i.clamp(1, len - 2);
    // Squared chords, so the limits are squared too.
    let step = |a: usize| {
        let (p, q) = (at(a), at(a + 1));
        (0..3).map(|k| f64::from(q[k] - p[k]).powi(2)).sum::<f64>()
    };
    let (before, after) = (step(middle - 1), step(middle));
    let longer = before.max(after);
    longer > CUT_RATIO * CUT_RATIO * before.min(after) && longer > CUT_FLOOR * CUT_FLOOR
}

/// Whether the sample at `(row, col)` of a grid of unit vectors is beside a cut,
/// along either axis. Lines drawn there would follow the jump and not the globe.
pub(super) fn beside_cut(vectors: &[[f32; 3]], width: usize, row: usize, col: usize) -> bool {
    uneven(|c| vectors[row * width + c], col, width)
        || uneven(|r| vectors[r * width + col], row, vectors.len() / width)
}

/// How far `value` is from the nearest multiple of `period`.
fn from_multiple(value: f64, period: f64) -> f64 {
    let past = value.rem_euclid(period);
    past.min(period - past)
}

/// The size of a field's gradient at `(row, col)`, in degrees per sample. With
/// `wrap`, each difference is taken the shorter way round 360 degrees before it
/// is divided by the distance it spans, so the antimeridian is no jump.
pub(super) fn gradient(field: &[f64], width: usize, row: usize, col: usize, wrap: bool) -> f64 {
    let dy = difference(|r| field[r * width + col], row, field.len() / width);
    let dx = difference(|c| field[row * width + c], col, width);
    // Only the size of each component counts, so its sign is not kept.
    let turn = |(change, span): (f64, f64)| {
        let change = if wrap {
            from_multiple(change, 360.0)
        } else {
            change
        };
        change / span
    };
    turn(dx).hypot(turn(dy))
}

/// How much of a sample the lines at multiples of `spacing` degrees cover,
/// 0 to 1, given the field's value and gradient there. A line narrower than a
/// sample never covers more than its width, so it fades instead of staying a
/// sample wide.
fn coverage(value: f64, spacing: f64, gradient: f64, half_width: f64) -> f64 {
    let distance = from_multiple(value, spacing);
    let widest = (2.0 * half_width).min(1.0);
    (half_width + 0.5 - distance / gradient.max(1e-12)).clamp(0.0, widest)
}

/// Latitude or longitude at a sample, and its gradient.
#[derive(Clone, Copy)]
pub(super) struct Field {
    pub degrees: f64,
    pub gradient: f64,
}

/// Draws the graticule over one sample, [`LINES`] in turn. Line widths are in
/// output pixels, and `scale` turns them into samples: the supersampling factor
/// times [`line_scale`].
pub(super) fn graticule(
    mut colour: [f64; 3],
    lat: Field,
    lon: Field,
    spacing: f64,
    scale: f64,
) -> [f64; 3] {
    for line in LINES {
        let field = if line.meridians { lon } else { lat };
        let covered = coverage(
            field.degrees,
            line.spacing.unwrap_or(spacing),
            field.gradient,
            line.half_width * scale,
        );
        colour = blend(colour, line.colour, covered * line.alpha);
    }
    colour
}

/// Draws the outline over a sample on the edge of the map.
pub(super) fn outline(colour: [f64; 3]) -> [f64; 3] {
    blend(colour, OUTLINE, OUTLINE_ALPHA)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn near(got: f64, want: f64) {
        assert!((got - want).abs() < 1e-12, "{got} != {want}");
    }

    #[test]
    fn distance_is_city_block_and_ignores_the_outside() {
        #[rustfmt::skip]
        let mut grid = [
            255, 255, 255, 255, 255,
            255, 255, 255, 255, 255,
            255,   0, 255, 255, 255,
            255, 255, 255, 255,   0,
        ];
        distance_to_zero(&mut grid, 5);
        #[rustfmt::skip]
        assert_eq!(grid, [
            3, 2, 3, 4, 3,
            2, 1, 2, 3, 2,
            1, 0, 1, 2, 1,
            2, 1, 2, 1, 0,
        ]);
        let mut all = [255; 6];
        distance_to_zero(&mut all, 3);
        assert_eq!(all, [255; 6]);
    }

    #[test]
    fn distance_does_not_wrap_between_rows() {
        #[rustfmt::skip]
        let mut grid = [
            255, 255, 255,   0,
              0, 255, 255, 255,
        ];
        distance_to_zero(&mut grid, 4);
        #[rustfmt::skip]
        assert_eq!(grid, [
            1, 2, 1, 0,
            0, 1, 2, 1,
        ]);
    }

    #[test]
    fn gradient_is_central_inside_and_one_sided_at_the_ends() {
        // np.gradient of this gives, by columns [1, 2.5, 4] and by rows 10.
        #[rustfmt::skip]
        let field = [
             0.0,  1.0,  5.0,
            10.0, 11.0, 15.0,
            20.0, 21.0, 25.0,
        ];
        for row in 0..3 {
            for (col, dx) in [(0, 1.0), (1, 2.5), (2, 4.0)] {
                near(gradient(&field, 3, row, col, false), f64::hypot(dx, 10.0));
            }
        }
        near(gradient(&[4.0, 7.0], 2, 0, 1, false), 3.0);
        near(gradient(&[4.0, 7.0], 1, 1, 0, false), 3.0);
        near(gradient(&[4.0], 1, 0, 0, false), 0.0);
    }

    #[test]
    fn longitude_gradient_wraps_before_dividing() {
        // One-sided, a jump of 358 is a step of 2 the other way.
        near(gradient(&[179.0, -179.0], 2, 0, 0, true), 2.0);
        near(gradient(&[179.0, -179.0], 1, 0, 0, true), 2.0);
        near(gradient(&[179.0, -179.0], 2, 0, 0, false), 358.0);
        // Central, over two samples that are 2 degrees apart in all.
        near(gradient(&[179.0, 180.0, -179.0], 3, 0, 1, true), 1.0);
        near(gradient(&[179.0, 180.0, -179.0], 1, 1, 0, true), 1.0);
        near(gradient(&[-179.0, 180.0, 179.0], 3, 0, 1, true), 1.0);
    }

    #[test]
    fn coverage_ramps_over_the_last_sample() {
        // Lines every 30 degrees, 2 degrees to a sample, half width 0.65.
        for (value, want) in [
            (30.0, 1.0),
            (30.2, 1.0),
            (31.0, 0.65),
            (29.0, 0.65),
            (-59.0, 0.65),
            (32.0, 0.15),
            (32.3, 0.0),
            (45.0, 0.0),
        ] {
            near(coverage(value, 30.0, 2.0, 0.65), want);
        }
        // A flat field is covered only where it is exactly on a line.
        near(coverage(0.0, 30.0, 0.0, 0.65), 1.0);
        near(coverage(1e-9, 30.0, 0.0, 0.65), 0.0);
    }

    #[test]
    fn lines_thin_as_the_root_of_the_width_on_small_maps() {
        for (width, want) in [
            (1, 0.001_f64.sqrt()),
            (10, 0.1),
            (250, 0.5),
            (640, 0.8),
            (1000, 1.0),
            (1001, 1.0),
            (8000, 1.0),
        ] {
            near(line_scale(width), want);
        }
    }

    /// Across a line the coverage adds up to its width, however narrow.
    #[test]
    fn a_thin_line_fades_and_keeps_its_width() {
        near(coverage(0.0, 30.0, 1.0, 0.2), 0.4);
        near(coverage(0.3, 30.0, 1.0, 0.2), 0.4);
        near(coverage(0.5, 30.0, 1.0, 0.2), 0.2);
        near(coverage(0.7, 30.0, 1.0, 0.2), 0.0);
        near(coverage(0.0, 30.0, 1.0, 0.5), 1.0);
        for half_width in [0.01, 0.2, 0.5, 0.65, 1.7] {
            // Sample centres a thousandth of a sample apart.
            let sum: f64 = (-5000..5000)
                .map(|i| coverage(f64::from(i) * 0.001, 30.0, 1.0, half_width))
                .sum();
            let width = sum * 0.001;
            assert!(
                (width - 2.0 * half_width).abs() < 2e-3,
                "{width} for {half_width}"
            );
        }
    }

    fn drawn(lat: (f64, f64), lon: (f64, f64)) -> [f64; 3] {
        let field = |(degrees, gradient)| Field { degrees, gradient };
        graticule([100.0; 3], field(lat), field(lon), 30.0, 2.0)
    }

    #[test]
    fn graticule_layers_in_order() {
        // On a meridian that is not the prime one, between parallels: the halo,
        // then the white line.
        let got = drawn((15.0, 1.0), (60.0, 1.0));
        for (g, halo) in got.iter().zip(BACKGROUND_HALO) {
            let under = 100.0 * 0.68 + halo * 0.32;
            near(*g, under * 0.4 + 255.0 * 0.6);
        }
        // Where the equator crosses the prime meridian, all six layers.
        let got = drawn((0.0, 1.0), (0.0, 1.0));
        for (g, halo) in got.iter().zip(BACKGROUND_HALO) {
            let mut want = 100.0;
            for (line, alpha) in [
                (halo, 0.32),
                (halo, 0.32),
                (255.0, 0.6),
                (255.0, 0.6),
                (255.0, 0.8),
                (255.0, 0.8),
            ] {
                want = want * (1.0 - alpha) + line * alpha;
            }
            near(*g, want);
        }
        // Half widths double with the scale: at 3 samples off a line, the halo
        // (3.4 + 0.5 - 3) covers 0.9 and the white line (1.3 + 0.5 - 3) none.
        let got = drawn((15.0, 1.0), (63.0, 1.0));
        for (g, halo) in got.iter().zip(BACKGROUND_HALO) {
            near(*g, 100.0 * (1.0 - 0.9 * 0.32) + halo * 0.9 * 0.32);
        }
    }

    /// Unit vectors on the equator at these longitudes, in degrees.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "as the renderer keeps them"
    )]
    fn equator(longitudes: &[f64]) -> Vec<[f32; 3]> {
        longitudes
            .iter()
            .map(|lon| {
                let lon = lon.to_radians();
                [lon.sin() as f32, 0.0, lon.cos() as f32]
            })
            .collect()
    }

    /// Which samples of a line are beside a cut, lying along a row or a column.
    fn torn(longitudes: &[f64]) -> Vec<bool> {
        let vectors = equator(longitudes);
        let len = vectors.len();
        let along_row: Vec<bool> = (0..len).map(|i| beside_cut(&vectors, len, 0, i)).collect();
        let along_column: Vec<bool> = (0..len).map(|i| beside_cut(&vectors, 1, i, 0)).collect();
        assert_eq!(along_row, along_column);
        along_row
    }

    #[test]
    fn a_cut_is_a_step_far_longer_than_its_neighbour() {
        // Steps of 1 degree, then one of 30, then of 1: only the two samples on
        // the long step are beside it.
        assert_eq!(
            torn(&[0.0, 1.0, 2.0, 3.0, 33.0, 34.0, 35.0]),
            [false, false, false, true, true, false, false]
        );
        // The same at a hundredth of the size.
        assert_eq!(
            torn(&[0.0, 0.01, 0.02, 0.03, 0.33, 0.34, 0.35]),
            [false, false, false, true, true, false, false]
        );
        // Even steps of any size are no cut.
        for step in [0.001, 1.0, 25.0, 60.0] {
            let even: Vec<f64> = (0..5).map(|i| f64::from(i) * step).collect();
            assert_eq!(torn(&even), [false; 5], "{step}");
        }
    }

    #[test]
    fn the_limit_is_four_times() {
        // Chords of 1 and 3.99 or 4.01 units, small enough to be their angles.
        assert_eq!(torn(&[0.0, 0.01, 0.0499]), [false; 3]);
        assert_eq!(torn(&[0.0, 0.01, 0.0501]), [true; 3]);
        assert_eq!(torn(&[0.0, 0.0399, 0.0499]), [false; 3]);
        assert_eq!(torn(&[0.0, 0.0401, 0.0501]), [true; 3]);
    }

    #[test]
    fn a_cut_at_the_end_of_a_line_is_found() {
        assert_eq!(torn(&[0.0, 30.0, 31.0, 32.0]), [true, true, false, false]);
        assert_eq!(torn(&[0.0, 1.0, 2.0, 32.0]), [false, false, true, true]);
    }

    #[test]
    fn exactly_at_a_limit_is_no_cut() {
        let line = |xs: [f32; 3]| xs.map(|x| [x, 0.0, 0.0]);
        let torn = |xs| beside_cut(&line(xs), 3, 0, 1);
        // Steps of 1/4 and 1: four times, and not more.
        assert!(!torn([0.0, 0.25, 1.25]));
        assert!(torn([0.0, 0.25, 1.5]));
        // A step of the floor itself, beside none.
        let floor = 2.0_f32.powi(-20);
        assert!(!torn([0.0, 0.0, floor]));
        assert!(torn([0.0, 0.0, 2.0 * floor]));
    }

    #[test]
    fn rounding_noise_and_short_lines_are_no_cut() {
        // 1e-8 radians is under the floor of 1e-6, 1e-4 over it.
        let degrees = f64::to_degrees;
        assert_eq!(torn(&[0.0, 0.0, degrees(1e-8)]), [false; 3]);
        assert_eq!(torn(&[0.0, 0.0, degrees(1e-4)]), [true; 3]);
        assert_eq!(torn(&[0.0, 90.0]), [false; 2]);
        assert_eq!(torn(&[0.0]), [false]);
    }

    #[test]
    fn either_axis_can_be_cut() {
        // Even along the rows, and a long step down the middle column.
        let lon = [0.0, 1.0, 2.0, 1.0, 2.0, 3.0, 2.0, 40.0, 4.0];
        let vectors = equator(&lon);
        assert!(beside_cut(&vectors, 3, 1, 1));
        assert!(!beside_cut(&vectors, 3, 0, 0));
    }

    #[test]
    fn outline_is_mostly_its_own_colour() {
        for (g, w) in outline([100.0, 0.0, 200.0])
            .iter()
            .zip([152.8, 112.2, 207.7])
        {
            near(*g, w);
        }
    }
}
