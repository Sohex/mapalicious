//! Taking the kinks out of the mesh.
//!
//! The mesh map is linear on each small triangle, so every line on the globe
//! bends where it crosses one of their sides. Averaging it over a small disc
//! rounds those bends off, and the average is tabulated [`FINE`] to a face side
//! as the control points of the spline in [`super::spline`].
//!
//! The vertices of the tetrahedron are cone points, where an average over a
//! disc of fixed size would have no slope and so shrink the map to nothing. So
//! the disc shrinks to nothing there instead.

use super::{Table, to_vertex};

/// Table points along each side of a face.
pub(crate) const FINE: u8 = 128;

/// The disc's radius far from the vertices, in face sides.
const RADIUS: f64 = 0.08;
/// How fast it grows with the distance from a vertex.
const SLOPE: f64 = 0.8;
/// Samples of the mesh along the disc's radius.
const DISC: i32 = 8;
/// Grid steps either way that hold the whole disc: on axes 60 degrees apart it
/// reaches `2 / sqrt(3)` times [`DISC`] steps along each.
const REACH: i32 = 10;

/// The disc's radius at distance `d` from the nearest vertex.
fn radius(d: f64) -> f64 {
    RADIUS * (SLOPE * d / RADIUS).tanh()
}

/// Sample offsets in the unit disc and their weights, which fall smoothly to
/// nothing at the rim. They lie on a triangular grid along the lattice's own
/// axes, so they have its symmetries.
pub(super) fn disc() -> Vec<([f64; 2], f64)> {
    let m = DISC;
    let mut out = Vec::new();
    for i in -REACH..=REACH {
        for j in -REACH..=REACH {
            // The squared length, on axes 60 degrees apart, over that of the radius.
            let s = f64::from(i * i + i * j + j * j) / f64::from(m * m);
            if s < 1.0 {
                let offset = [f64::from(i) / f64::from(m), f64::from(j) / f64::from(m)];
                out.push((offset, (1.0 - s) * (1.0 - s)));
            }
        }
    }
    out
}

/// The mesh map averaged over the disc about lattice point `(p, q)`, in face
/// sides, not yet normalised.
pub(super) fn average(mesh: &Table, disc: &[([f64; 2], f64)], p: f64, q: f64) -> [f64; 3] {
    let r = radius(to_vertex(p, q).sqrt());
    let mut sum = [0.0; 3];
    for &([dp, dq], weight) in disc {
        let chord = mesh.chord(p + r * dp, q + r * dq);
        for (total, value) in sum.iter_mut().zip(chord) {
            *total += weight * value;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_radius_vanishes_at_a_vertex_and_levels_off() {
        assert!(radius(0.0).abs() < 1e-18);
        assert!((radius(1e-6) - SLOPE * 1e-6).abs() < 1e-14);
        assert!((radius(1.0) - RADIUS).abs() < 1e-8);
    }

    /// Twelve rotations and mirrorings of the lattice keep the samples.
    #[test]
    fn the_samples_have_the_lattices_symmetries() {
        let samples = disc();
        // Grid points strictly inside a radius of 8 steps.
        assert_eq!(samples.len(), 235);
        let steps = |c: f64| {
            let c = c * f64::from(DISC);
            assert!((c - c.round()).abs() < 1e-12);
            #[allow(clippy::cast_possible_truncation, reason = "a small whole number")]
            let c = c.round() as i32;
            c
        };
        let find = |i: i32, j: i32| {
            let found = samples
                .iter()
                .find(|(o, _)| (steps(o[0]), steps(o[1])) == (i, j));
            found.map(|&(_, w)| w)
        };
        for &([p, q], weight) in &samples {
            let (i, j) = (steps(p), steps(q));
            assert!(weight > 0.0 && weight <= 1.0);
            // A sixth of a turn, and a mirror.
            for (a, b) in [(-j, i + j), (j, i)] {
                let other = find(a, b).expect("the image of a sample");
                assert!((other - weight).abs() < 1e-15, "({i}, {j})");
            }
        }
        assert_eq!(find(0, 0), Some(1.0));
        assert_eq!(find(4, 0), Some(0.5625));
    }
}
