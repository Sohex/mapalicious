//! `--land-when`: which of a NetCDF variable's values mean land.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

/// How far apart, relative to the number given, a value may be and still be
/// that number: what storing it in single precision can do to it.
const SAME: f64 = 1.0 / (1 << 24) as f64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Comparison {
    Equal,
    NotEqual,
    Less,
    AtMost,
    Greater,
    AtLeast,
}

/// Longest first, so that `<=` is not read as `<`.
const COMPARISONS: [(&str, Comparison); 6] = [
    ("==", Comparison::Equal),
    ("!=", Comparison::NotEqual),
    ("<=", Comparison::AtMost),
    (">=", Comparison::AtLeast),
    ("<", Comparison::Less),
    (">", Comparison::Greater),
];

/// A test of a value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LandTest {
    Compare(Comparison, f64),
    /// Any one of these.
    In(Vec<f64>),
}

fn same(value: f64, given: f64) -> bool {
    (value - given).abs() <= SAME * given.abs()
}

impl LandTest {
    #[cfg_attr(not(feature = "netcdf"), allow(dead_code))]
    pub(crate) fn holds(&self, value: f64) -> bool {
        match *self {
            Self::Compare(comparison, given) => {
                let order = if same(value, given) {
                    Ordering::Equal
                } else {
                    value.total_cmp(&given)
                };
                match comparison {
                    Comparison::Equal => order.is_eq(),
                    Comparison::NotEqual => order.is_ne(),
                    Comparison::Less => order.is_lt(),
                    Comparison::AtMost => order.is_le(),
                    Comparison::Greater => order.is_gt(),
                    Comparison::AtLeast => order.is_ge(),
                }
            }
            Self::In(ref list) => list.iter().any(|&given| same(value, given)),
        }
    }
}

impl FromStr for LandTest {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wanted = || {
            "expected a comparison such as \"== 1\", \">= 0.5\" or \"> 0\", or a list such as \
             \"in 1,2,5\""
                .to_owned()
        };
        let number = |part: &str| {
            let number: f64 = part.trim().parse().map_err(|_| wanted())?;
            if number.is_finite() {
                Ok(number)
            } else {
                Err(wanted())
            }
        };
        let text = text.trim();
        if let Some(list) = text.strip_prefix("in")
            && list.starts_with(char::is_whitespace)
        {
            return Ok(Self::In(
                list.split(',').map(number).collect::<Result<_, _>>()?,
            ));
        }
        let (comparison, rest) = COMPARISONS
            .iter()
            .find_map(|&(sign, comparison)| Some((comparison, text.strip_prefix(sign)?)))
            .ok_or_else(wanted)?;
        Ok(Self::Compare(comparison, number(rest)?))
    }
}

/// As it is typed.
impl fmt::Display for LandTest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compare(comparison, given) => {
                let sign = COMPARISONS
                    .iter()
                    .find(|(_, c)| c == comparison)
                    .map_or("", |(sign, _)| sign);
                write!(f, "{sign} {given}")
            }
            Self::In(list) => {
                let list: Vec<String> = list.iter().map(f64::to_string).collect();
                write!(f, "in {}", list.join(","))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn test(text: &str) -> LandTest {
        text.parse().unwrap()
    }

    #[test]
    fn each_comparison_at_below_and_above() {
        for (text, below, at, above) in [
            ("== 1", false, true, false),
            ("!=1", true, false, true),
            ("< 1", true, false, false),
            ("<=1", true, true, false),
            ("  >   1 ", false, false, true),
            (">= 1", false, true, true),
        ] {
            let test = test(text);
            assert_eq!(
                [0.5, 1.0, 1.5].map(|v| test.holds(v)),
                [below, at, above],
                "{text}"
            );
        }
        let list = test("in 1, 2,5");
        let got: Vec<bool> = (0..7).map(|v| list.holds(f64::from(v))).collect();
        assert_eq!(got, [false, true, true, false, false, true, false]);
    }

    #[test]
    fn a_number_stored_in_single_precision_is_that_number() {
        for given in [0.1, -0.7, 1234.567] {
            #[allow(clippy::cast_possible_truncation, reason = "what a file does")]
            let stored = f64::from(given as f32);
            let text = |sign: &str| test(&format!("{sign} {given}"));
            assert!(
                text("==").holds(stored) && !text("!=").holds(stored),
                "{given}"
            );
            assert!(
                text(">=").holds(stored) && text("<=").holds(stored),
                "{given}"
            );
            assert!(
                !text(">").holds(stored) && !text("<").holds(stored),
                "{given}"
            );
        }
        // Whole numbers next to one another stay apart, and nothing else is 0.
        assert!(!test("== 1000000").holds(1_000_001.0));
        assert!(!test("== 0").holds(1e-30));
        assert!(test("> 0").holds(1e-30));
        assert!(!test("== 1").holds(1.000_001));
    }

    #[test]
    fn what_is_not_a_test_says_what_one_is() {
        for text in [
            "",
            "1",
            "= 1",
            "=> 1",
            "> x",
            ">",
            "in",
            "in ",
            "in1,2",
            "in 1,,2",
            "in 1,",
            "== nan",
            "< inf",
            "== 1 2",
            "into 3",
            "between 1,2",
        ] {
            let got = text.parse::<LandTest>().unwrap_err();
            assert!(got.contains("comparison"), "{text}: {got}");
        }
    }

    fn any_test() -> impl Strategy<Value = LandTest> {
        let number = -1e9..1e9_f64;
        prop_oneof![
            (0..6_usize, number.clone()).prop_map(|(c, v)| LandTest::Compare(COMPARISONS[c].1, v)),
            proptest::collection::vec(number, 1..5).prop_map(LandTest::In),
        ]
    }

    proptest! {
        #[test]
        fn a_test_reads_back_as_it_is_shown(test in any_test()) {
            prop_assert_eq!(test.to_string().parse::<LandTest>(), Ok(test));
        }

        #[test]
        fn any_text_is_read_or_refused(text in "[ inbetw<>=!0-9.,eE+-]{0,20}|.{0,20}") {
            let _ = text.parse::<LandTest>();
        }

        #[test]
        fn opposite_tests_disagree(value in -10.0..10.0_f64, given in -10_i32..10) {
            for (one, other) in [("==", "!="), ("<", ">="), (">", "<=")] {
                let holds = |sign| test(&format!("{sign} {given}")).holds(value);
                prop_assert_ne!(holds(one), holds(other));
            }
        }
    }
}
