//! Rotations, against closed forms.

// Quaternion and vector components go by their usual one-letter names.
#![allow(clippy::many_single_char_names)]

use mapalicious::Orientation;
use proptest::prelude::*;

fn turn([w, x, y, z]: [f64; 4]) -> Orientation {
    Orientation::new(w, x, y, z).expect("a usable quaternion")
}

/// The same to rounding. A turn's matrix and its use each round a dozen times,
/// by 1.1e-16 at most, and what is compared here has up to three turns in it.
fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 4e-15)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Rodrigues' formula: `v` turned by `angle` about the unit `axis`.
fn rodrigues(axis: [f64; 3], angle: f64, v: [f64; 3]) -> [f64; 3] {
    let [a, b, c] = axis;
    let [x, y, z] = v;
    let cross = [b * z - c * y, c * x - a * z, a * y - b * x];
    let (sin, cos) = angle.sin_cos();
    let along = dot(axis, v) * (1.0 - cos);
    std::array::from_fn(|i| v[i] * cos + cross[i] * sin + axis[i] * along)
}

const X: [f64; 3] = [1.0, 0.0, 0.0];
const Y: [f64; 3] = [0.0, 1.0, 0.0];
const Z: [f64; 3] = [0.0, 0.0, 1.0];

#[test]
#[allow(clippy::float_cmp, reason = "these results are exact")]
fn quarter_turns_are_active_and_right_handed() {
    let h = 0.5f64.sqrt();
    for (q, from, to) in [
        ([h, h, 0.0, 0.0], Y, Z),
        ([h, 0.0, h, 0.0], Z, X),
        ([h, 0.0, 0.0, h], X, Y),
    ] {
        assert!(close(turn(q).rotate(from), to), "{q:?}");
    }
    // A third of a turn about (1, 1, 1) cycles the axes.
    let third = turn([0.5; 4]);
    assert!(close(third.rotate(X), Y));
    assert!(close(third.rotate(Y), Z));
    assert!(close(third.rotate(Z), X));
    // The matrix is by rows, so its columns are where the axes go.
    assert_eq!(
        third.matrix(),
        [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
}

#[test]
fn composition_applies_the_first_one_first() {
    let h = 0.5f64.sqrt();
    let about_x = turn([h, h, 0.0, 0.0]);
    let about_y = turn([h, 0.0, h, 0.0]);
    // y goes to z about x, then z goes to x about y.
    assert!(close(about_x.then(about_y).rotate(Y), X));
    // About y leaves y alone, then about x takes it to z.
    assert!(close(about_y.then(about_x).rotate(Y), Z));
}

#[test]
#[allow(clippy::float_cmp, reason = "these results are exact")]
fn any_length_is_normalised() {
    for k in [1.0, 2.0, 1e-300, 1e300, f64::MAX, f64::from_bits(1)] {
        let q = Orientation::new(k, -k, k, -k).expect("not zero");
        assert_eq!(q.quaternion(), [0.5, -0.5, 0.5, -0.5], "{k:e}");
        assert_eq!(turn([k, 0.0, 0.0, 0.0]), Orientation::IDENTITY, "{k:e}");
        assert_eq!(
            turn([0.0, 0.0, 0.0, -k]).quaternion(),
            [0.0, 0.0, 0.0, -1.0]
        );
    }
}

#[test]
fn zero_and_non_finite_quaternions_are_refused() {
    assert_eq!(Orientation::new(0.0, -0.0, 0.0, 0.0), None);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for at in 0..4 {
            let mut q = [1.0; 4];
            q[at] = bad;
            let [w, x, y, z] = q;
            assert_eq!(Orientation::new(w, x, y, z), None, "{q:?}");
        }
    }
}

#[test]
#[allow(clippy::float_cmp, reason = "these results are exact")]
fn the_identity_moves_nothing() {
    let v = [0.48, -0.6, 0.64];
    assert_eq!(Orientation::IDENTITY.rotate(v), v);
    assert_eq!(Orientation::IDENTITY.inverse(), Orientation::IDENTITY);
}

fn quaternion() -> impl Strategy<Value = [f64; 4]> {
    prop::array::uniform4(-1.0..1.0f64)
        .prop_filter("too short", |q| q.iter().map(|c| c * c).sum::<f64>() > 1e-2)
}

fn vector() -> impl Strategy<Value = [f64; 3]> {
    prop::array::uniform3(-1.0..1.0f64)
}

proptest! {
    #[test]
    fn rotation_agrees_with_rodrigues(
        axis in vector().prop_filter("too short", |a| dot(*a, *a) > 1e-2),
        angle in -7.0..7.0f64,
        v in vector(),
    ) {
        let length = dot(axis, axis).sqrt();
        let axis = axis.map(|c| c / length);
        let (sin, cos) = (angle / 2.0).sin_cos();
        let q = turn([cos, axis[0] * sin, axis[1] * sin, axis[2] * sin]);
        let got = q.rotate(v);
        prop_assert!(close(got, rodrigues(axis, angle, v)), "{got:?}");
    }

    #[test]
    fn the_inverse_undoes(q in quaternion(), v in vector()) {
        let q = turn(q);
        prop_assert!(close(q.inverse().rotate(q.rotate(v)), v));
        prop_assert!(close(q.then(q.inverse()).rotate(v), v));
    }

    #[test]
    fn composing_is_rotating_twice(a in quaternion(), b in quaternion(), v in vector()) {
        let (a, b) = (turn(a), turn(b));
        let both = a.then(b);
        prop_assert!(close(both.rotate(v), b.rotate(a.rotate(v))));
        let length: f64 = both.quaternion().iter().map(|c| c * c).sum();
        prop_assert!((length - 1.0).abs() < 1e-15);
    }

    #[test]
    fn nothing_panics(q in prop::array::uniform4(prop::num::f64::ANY)) {
        let [w, x, y, z] = q;
        if let Some(turn) = Orientation::new(w, x, y, z) {
            let length: f64 = turn.quaternion().iter().map(|c| c * c).sum();
            prop_assert!((length - 1.0).abs() < 1e-15, "{q:?}");
        }
    }
}
