//! The solver's random numbers. Each stream is named by the seed and what it is
//! for, so an answer depends on neither the threads nor the size of a batch.

use crate::Orientation;

/// What a stream is for.
#[derive(Clone, Copy, Debug)]
pub(super) enum Purpose {
    /// One random orientation of the search.
    Trial = 1,
    /// One chain of refinement.
    Chain = 2,
    /// One random attitude of the icosahedron.
    Attitude = 3,
    /// The jitter of one candidate net.
    Net = 4,
}

/// Whether a squared distance from the middle of the unit disc is that of a
/// point inside it, other than the middle itself.
fn in_the_disc(s: f64) -> bool {
    s > 0.0 && s < 1.0
}

/// `SplitMix64`.
#[derive(Clone, Debug)]
pub(super) struct Rng(u64);

impl Rng {
    /// The stream for `(seed, purpose, index)`.
    pub(super) fn stream(seed: u64, purpose: Purpose, index: u32) -> Self {
        let mixed = Self(seed).next_u64();
        let name = (purpose as u64) << 32 | u64::from(index);
        // Hashed once more, so that neighbouring streams do not run in step.
        Self(Self(mixed ^ name).next_u64())
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in -1 to 1.
    #[allow(clippy::cast_precision_loss, reason = "53 bits, which fit")]
    fn signed(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (2.0 / (1u64 << 53) as f64) - 1.0
    }

    /// A point uniform in the unit disc, other than its middle, and the square
    /// of its distance from the middle.
    fn in_disc(&mut self) -> (f64, f64, f64) {
        // One pair in five is outside, so 64 in a row are not to be had from
        // a working generator. Bounded, so that a broken one says so.
        std::iter::repeat_with(|| (self.signed(), self.signed()))
            .take(64)
            .map(|(a, b)| (a, b, a * a + b * b))
            .find(|&(_, _, s)| in_the_disc(s))
            .expect("a point in the disc")
    }

    /// Two independent standard normal numbers, by Marsaglia's polar method.
    pub(super) fn normal_pair(&mut self) -> [f64; 2] {
        let (a, b, s) = self.in_disc();
        let k = (-2.0 * s.ln() / s).sqrt();
        [a * k, b * k]
    }

    /// An orientation drawn uniformly from all rotations, by Marsaglia's
    /// method: two points in discs make a point uniform on the 3-sphere.
    #[allow(clippy::many_single_char_names, reason = "the method's names")]
    pub(super) fn orientation(&mut self) -> Orientation {
        let (a, b, s) = self.in_disc();
        let (c, d, t) = self.in_disc();
        let k = ((1.0 - s) / t).sqrt();
        Orientation::new(a, b, c * k, d * k).expect("a unit quaternion")
    }

    /// `from`, each component of its quaternion moved by a normal number of
    /// standard deviation `sigma`.
    #[allow(clippy::many_single_char_names, reason = "a quaternion's names")]
    pub(super) fn near(&mut self, from: Orientation, sigma: f64) -> Orientation {
        let [a, b] = self.normal_pair();
        let [c, d] = self.normal_pair();
        let [w, x, y, z] = from.quaternion();
        Orientation::new(w + sigma * a, x + sigma * b, y + sigma * c, z + sigma * d)
            // All four cancelling is not to be had from these numbers.
            .unwrap_or(from)
    }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, reason = "counts")]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    const N: u32 = 100_000;

    fn mean(values: impl Iterator<Item = f64>) -> f64 {
        values.sum::<f64>() / f64::from(N)
    }

    #[test]
    fn the_generator_is_splitmix64() {
        // The published outputs for seed 0.
        let mut rng = Rng(0);
        for want in [
            0xe220_a839_7b1d_cdaf,
            0x6e78_9e6a_a1b9_65f4,
            0x06c4_5d18_8009_454f,
        ] {
            assert_eq!(rng.next_u64(), want);
        }
    }

    #[test]
    fn neither_the_rim_nor_the_middle_is_in_the_disc() {
        for (s, inside) in [
            (0.0, false),
            (f64::MIN_POSITIVE, true),
            (1.0_f64.next_down(), true),
            (1.0, false),
            (1.5, false),
        ] {
            assert_eq!(in_the_disc(s), inside, "{s}");
        }
    }

    /// The step itself: each part of the quaternion moved by its own normal
    /// number, in order, and the whole brought back to unit length.
    #[test]
    fn a_neighbour_is_a_normal_step_in_each_part() {
        let from = Orientation::new(0.1, 0.7, -0.5, 0.5).unwrap();
        let mut rng = Rng(17);
        let mut same = rng.clone();
        let [a, b] = same.normal_pair();
        let [c, d] = same.normal_pair();
        let moved: Vec<f64> = from
            .quaternion()
            .iter()
            .zip([a, b, c, d])
            .map(|(part, step)| part + 0.25 * step)
            .collect();
        let length = moved.iter().map(|m| m * m).sum::<f64>().sqrt();
        let got = rng.near(from, 0.25).quaternion();
        for (got, moved) in got.iter().zip(moved) {
            assert!((got - moved / length).abs() < 1e-14, "{got}");
        }
    }

    #[test]
    fn every_name_is_its_own_stream() {
        let mut first = std::collections::HashSet::new();
        for seed in 0..4 {
            for purpose in [Purpose::Trial, Purpose::Chain] {
                for index in 0..4 {
                    let mut rng = Rng::stream(seed, purpose, index);
                    for _ in 0..8 {
                        assert!(first.insert(rng.next_u64()), "{seed} {purpose:?} {index}");
                    }
                }
            }
        }
    }

    /// A uniform unit quaternion has components of mean 0, mean square 1/4 and
    /// mean fourth power 1/8, unrelated to one another, and `|w|` has the
    /// density `4/pi sqrt(1 - w^2)`.
    #[test]
    fn orientations_are_uniform_on_the_3_sphere() {
        let all: Vec<[f64; 4]> = (0..N)
            .map(|i| Rng::stream(5, Purpose::Trial, i).orientation().quaternion())
            .collect();
        for i in 0..4 {
            assert!(mean(all.iter().map(|q| q[i])).abs() < 0.005, "{i}");
            assert!(
                (mean(all.iter().map(|q| q[i] * q[i])) - 0.25).abs() < 0.003,
                "{i}"
            );
            assert!(
                (mean(all.iter().map(|q| q[i].powi(4))) - 0.125).abs() < 0.003,
                "{i}"
            );
            for j in 0..i {
                assert!(
                    mean(all.iter().map(|q| q[i] * q[j])).abs() < 0.003,
                    "{i} {j}"
                );
            }
            for limit in [0.25_f64, 0.5, 0.75] {
                let below = all.iter().filter(|q| q[i].abs() < limit).count();
                let want = 2.0 / PI * (limit * (1.0 - limit * limit).sqrt() + limit.asin());
                assert!(
                    (below as f64 / f64::from(N) - want).abs() < 0.006,
                    "{i} {limit}"
                );
            }
        }
    }

    /// Turned by uniform rotations, a fixed vector is uniform on the sphere, so
    /// each of its components is uniform from -1 to 1.
    #[test]
    fn a_turned_vector_is_uniform_on_the_sphere() {
        let turned: Vec<[f64; 3]> = (0..N)
            .map(|i| {
                let q = Rng::stream(9, Purpose::Trial, i).orientation();
                q.rotate([0.6, 0.0, 0.8])
            })
            .collect();
        for axis in 0..3 {
            for limit in [-0.5, 0.0, 0.5] {
                let below = turned.iter().filter(|v| v[axis] < limit).count();
                let want = f64::midpoint(limit, 1.0);
                assert!(
                    (below as f64 / f64::from(N) - want).abs() < 0.006,
                    "{axis} {limit}"
                );
            }
        }
    }

    #[test]
    fn normal_numbers_have_the_normal_moments() {
        let mut rng = Rng(11);
        let pairs: Vec<[f64; 2]> = (0..N).map(|_| rng.normal_pair()).collect();
        for i in 0..2 {
            assert!(mean(pairs.iter().map(|p| p[i])).abs() < 0.012);
            assert!((mean(pairs.iter().map(|p| p[i] * p[i])) - 1.0).abs() < 0.015);
            assert!((mean(pairs.iter().map(|p| p[i].powi(4))) - 3.0).abs() < 0.12);
            let within = pairs.iter().filter(|p| p[i].abs() < 1.0).count();
            assert!((within as f64 / f64::from(N) - 0.682_689).abs() < 0.005);
        }
        assert!(mean(pairs.iter().map(|p| p[0] * p[1])).abs() < 0.012);
    }

    /// A small step `sigma` in each component turns the globe: the part of the
    /// step across the quaternion, three of the four, by twice its length.
    #[test]
    fn a_neighbour_is_turned_by_about_the_step() {
        let from = Orientation::new(0.5, -0.5, 0.5, 0.5).unwrap();
        for sigma in [0.06, 0.003] {
            let mut rng = Rng(13);
            let turns = (0..N).map(|_| {
                let to = rng.near(from, sigma).quaternion();
                let dot: f64 = from.quaternion().iter().zip(to).map(|(a, b)| a * b).sum();
                (2.0 * dot.abs().min(1.0).acos()).powi(2)
            });
            let want = 12.0 * sigma * sigma;
            assert!((mean(turns) / want - 1.0).abs() < 0.02, "{sigma}");
        }
    }
}
