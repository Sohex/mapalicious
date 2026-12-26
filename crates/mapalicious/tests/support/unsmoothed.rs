//! The tetrahedral rectangle as it was before smoothing, and as the published
//! map was drawn: linear on each of 16 x 16 small triangles to a face. It keeps
//! the renderer held to that picture; the library has no such map.

// Plane coordinates, lattice coordinates and weights have one-letter names.
#![allow(clippy::many_single_char_names)]

use std::collections::HashMap;

use mapalicious::{Extent, Projection};

use crate::support;

const SQRT_3: f64 = 1.732_050_807_568_877_2;

/// Which tetrahedron vertex is at lattice point `(i mod 2, j mod 2)`.
const VERTEX: [[usize; 2]; 2] = [[3, 0], [2, 1]];

pub struct Unsmoothed {
    /// The sphere point of each of the 32 x 32 fine lattice points.
    grid: HashMap<(i32, i32), [f64; 3]>,
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / length)
}

fn sum<const K: usize>(weights: [f64; K], points: [[f64; 3]; K]) -> [f64; 3] {
    std::array::from_fn(|axis| weights.iter().zip(&points).map(|(w, p)| w * p[axis]).sum())
}

impl Unsmoothed {
    /// From the Python's mesh.
    pub fn new() -> Self {
        let ijk = support::read_i32("mesh/face_vertices_ijk.npy");
        let weights = support::read_f64("mesh/face_weights.npy");
        let corners = [
            [1.0, 1.0, 1.0],
            [1.0, -1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
        ]
        .map(unit);
        let mut grid = HashMap::new();
        for i in 0..2 {
            for j in 0..2 {
                let face = [VERTEX[i][j], VERTEX[1 - i][j], VERTEX[i][1 - j]].map(|c| corners[c]);
                for (v, w) in ijk
                    .data
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .zip(weights.data.as_chunks::<3>().0)
                {
                    let point = unit(sum(*w, face));
                    let a = i32::try_from(i * 16).unwrap() + v[1];
                    let b = i32::try_from(j * 16).unwrap() + v[2];
                    for (a, b) in [(a, b), (-a, -b)] {
                        grid.insert((a.rem_euclid(32), b.rem_euclid(32)), point);
                    }
                }
            }
        }
        Self { grid }
    }
}

impl Projection for Unsmoothed {
    fn extent(&self) -> Extent {
        Extent {
            x_min: 0.0,
            x_max: SQRT_3,
            y_min: 0.0,
            y_max: 1.0,
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        if !((0.0..=SQRT_3).contains(&x) && (0.0..=1.0).contains(&y)) {
            return None;
        }
        let q = (x * (2.0 / SQRT_3) - 1.0) * 16.0;
        let p = y * 16.0 - q / 2.0;
        let (pa, qb) = (p.floor(), q.floor());
        let (g, h) = (p - pa, q - qb);
        #[allow(
            clippy::cast_possible_truncation,
            reason = "whole numbers within two periods of zero"
        )]
        let (a, b) = (pa as i32, qb as i32);
        let c = (g + h - 1.0).max(0.0);
        let points = [(a, b), (a + 1, b), (a, b + 1), (a + 1, b + 1)]
            .map(|(a, b)| self.grid[&(a.rem_euclid(32), b.rem_euclid(32))]);
        Some(unit(sum([1.0 - g - h + c, g - c, h - c, c], points)))
    }
}
