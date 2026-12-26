//! What is drawn over the picture: the graticule and the outline, and what they
//! need to know about a sample's neighbours.

const BACKGROUND_HALO: [f64; 3] = [6.0, 10.0, 16.0];
const WHITE: [f64; 3] = [255.0, 255.0, 255.0];
const OUTLINE: [f64; 3] = [196.0, 204.0, 214.0];

/// A change of this many degrees or more in one sample is a cut, not a line.
const SEAM_DEGREES: f64 = 20.0;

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

/// The change in `value` per sample at index `i` of `0..len`: a central
/// difference, one-sided at the ends, and 0 if there is only one sample.
#[allow(clippy::cast_precision_loss, reason = "0, 1 or 2")]
fn difference(value: impl Fn(usize) -> f64, i: usize, len: usize) -> f64 {
    let (low, high) = (i.saturating_sub(1), (i + 1).min(len - 1));
    (value(high) - value(low)) / (high - low).max(1) as f64
}

/// How far `value` is from the nearest multiple of `period`.
fn from_multiple(value: f64, period: f64) -> f64 {
    let past = value.rem_euclid(period);
    past.min(period - past)
}

/// The size of a field's gradient at `(row, col)`, in degrees per sample. With
/// `wrap`, each component is taken the shorter way round 360 degrees after the
/// difference, as the Python does.
///
/// That is after halving a central difference, so a jump of 360 across the
/// antimeridian comes out as 180 and reads as a seam.
pub(super) fn gradient(field: &[f64], width: usize, row: usize, col: usize, wrap: bool) -> f64 {
    let dy = difference(|r| field[r * width + col], row, field.len() / width);
    let dx = difference(|c| field[row * width + c], col, width);
    // Only the size of each component counts, so its sign is not kept.
    let turn = |d: f64| if wrap { from_multiple(d, 360.0) } else { d };
    turn(dx).hypot(turn(dy))
}

/// How much of a sample the lines at multiples of `spacing` degrees cover,
/// 0 to 1, given the field's value and gradient there.
fn coverage(value: f64, spacing: f64, gradient: f64, half_width: f64) -> f64 {
    let distance = from_multiple(value, spacing);
    (half_width + 0.5 - distance / gradient.max(1e-12)).clamp(0.0, 1.0)
}

/// Latitude or longitude at a sample, and its gradient.
#[derive(Clone, Copy)]
pub(super) struct Field {
    pub degrees: f64,
    pub gradient: f64,
}

/// Draws the graticule over one sample: a dark halo under a light line, then
/// the equator, prime meridian and antimeridian heavier. `scale` is the
/// supersampling factor, which line widths grow with.
pub(super) fn graticule(
    mut colour: [f64; 3],
    lat: Field,
    lon: Field,
    spacing: f64,
    scale: f64,
) -> [f64; 3] {
    if lat.gradient >= SEAM_DEGREES || lon.gradient >= SEAM_DEGREES {
        return colour;
    }
    for (field, spacing, half_width, line, alpha) in [
        (lat, spacing, 1.7, BACKGROUND_HALO, 0.32),
        (lon, spacing, 1.7, BACKGROUND_HALO, 0.32),
        (lat, spacing, 0.65, WHITE, 0.60),
        (lon, spacing, 0.65, WHITE, 0.60),
        (lat, 180.0, 0.95, WHITE, 0.80),
        (lon, 180.0, 0.95, WHITE, 0.80),
    ] {
        let covered = coverage(field.degrees, spacing, field.gradient, half_width * scale);
        colour = blend(colour, line, covered * alpha);
    }
    colour
}

/// Draws the outline over a sample on the edge of the map.
pub(super) fn outline(colour: [f64; 3]) -> [f64; 3] {
    blend(colour, OUTLINE, 0.55)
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
    fn longitude_gradient_wraps_after_halving() {
        // One-sided, a jump of 358 is a step of 2 the other way.
        near(gradient(&[179.0, -179.0], 2, 0, 0, true), 2.0);
        near(gradient(&[179.0, -179.0], 1, 0, 0, true), 2.0);
        near(gradient(&[179.0, -179.0], 2, 0, 0, false), 358.0);
        // Central, it is halved to -179 first and so stays: the Python's
        // behaviour, kept on purpose.
        near(gradient(&[179.0, 180.0, -179.0], 3, 0, 1, true), 179.0);
        near(gradient(&[179.0, 180.0, -179.0], 1, 1, 0, true), 179.0);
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

    #[test]
    fn nothing_is_drawn_across_a_seam() {
        for (lat, lon) in [(20.0, 1.0), (1.0, 20.0), (25.0, 25.0)] {
            for (g, w) in drawn((0.0, lat), (0.0, lon)).iter().zip([100.0; 3]) {
                near(*g, w);
            }
        }
        assert!(drawn((0.0, 19.999), (0.0, 19.999))[0] > 200.0);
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
