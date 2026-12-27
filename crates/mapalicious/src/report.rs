//! What is said of a detected mask and of a solution: the command line and the
//! web page say the same.

use crate::{CONFIDENT, Doubt, Score, Solution, Tier};

/// The colours laid half over land and sea to show a mask, and the colour of
/// the coast between them.
pub const LAND_TINT: [u8; 3] = [255, 120, 0];
pub const SEA_TINT: [u8; 3] = [0, 30, 110];
pub const COAST_TINT: [u8; 3] = [255, 0, 255];

/// Less land than this, or less sea, and something is probably wrong.
const NEARLY_NONE: f64 = 0.01;
/// The confidence from which a mask is said to be surer than fair.
const HIGH: f64 = 0.9;

/// A number that is not negative, to `places` decimal places, as `{:.*}` writes
/// it (but for some that are next to half way). Writing it that way would bring
/// the printing of any floating point number into the browser's download, which
/// is 8 KB of it.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "shares and small numbers"
)]
pub(crate) fn fixed(value: f64, places: u32) -> String {
    let unit = 10_u64.pow(places);
    #[allow(clippy::cast_precision_loss, reason = "a small power of ten")]
    let scaled = (value * unit as f64).round_ties_even() as u64;
    let width = places as usize;
    format!("{}.{:0width$}", scaled / unit, scaled % unit)
}

/// Cut off, not rounded, so that a low confidence never reads as enough.
fn two_places(confidence: f64) -> f64 {
    (confidence * 100.0).floor() / 100.0
}

/// How sure the look of a picture made [`detect_land`](crate::detect_land), and
/// of what: a line each. `unsure` is the share of the globe whose colours did
/// not say.
#[must_use]
pub fn confidence_report(confidence: f64, unsure: f64, doubt: Option<Doubt>) -> Vec<String> {
    let word = if confidence >= HIGH {
        "high"
    } else if confidence >= CONFIDENT {
        "fair"
    } else {
        "low"
    };
    let shown = fixed(two_places(confidence), 2);
    let mut said = vec![format!("confidence {word}: {shown} out of 1")];
    if unsure >= 0.001 {
        said.push(format!(
            "unsure: {}% of the globe has colours that do not say, and was settled by what \
             lies round it",
            fixed(unsure * 100.0, 1)
        ));
    }
    if let Some(doubt) = doubt {
        said.push(format!("against it: {doubt}"));
    }
    said
}

/// What to say of a mask with hardly any land, or hardly any sea.
#[must_use]
pub fn land_warning(fraction: f64) -> Option<&'static str> {
    if fraction < NEARLY_NONE {
        Some(
            "warning: hardly any of it is land; the test or the source is probably wrong or \
             backwards",
        )
    } else if fraction > 1.0 - NEARLY_NONE {
        Some(
            "warning: hardly any of it is sea; the test or the source is probably wrong or \
             backwards",
        )
    } else {
        None
    }
}

/// How good a solution is, a line each.
#[must_use]
pub fn verdict(found: &Solution) -> Vec<String> {
    let Score {
        cut,
        shape_excess,
        misscaled,
    } = found.score;
    // Without a tenth that is nought.
    let percent = |share: f64| {
        let shown = fixed(share * 100.0, 1);
        shown
            .strip_suffix(".0")
            .map_or(shown.clone(), str::to_owned)
    };
    let (most_cut, most_wrong) = Tier::Usual.limits();
    let usual = format!(
        "{}% of the cut on land and {}% of the land badly mis-sized",
        percent(most_cut),
        percent(most_wrong)
    );
    let (cut_now, wrong_now) = found.tier.limits();
    let how = match found.tier {
        Tier::Usual => format!("within the usual limits: at most {usual}"),
        Tier::Wider => format!(
            "nothing was found within the usual limits, at most {usual}, so they were loosened \
             to {}% and {}%",
            percent(cut_now),
            percent(wrong_now)
        ),
        Tier::Any => format!(
            "nothing was found within the usual limits, at most {usual}, nor within loosened \
             ones, so this is the best shape whatever the cut and the sizes"
        ),
    };
    vec![
        format!("{}% of the map's cut is land", fixed(cut * 100.0, 1)),
        format!(
            "shapes on land are stretched by {} on average, 0 being true",
            fixed(shape_excess, 3)
        ),
        format!(
            "{}% of the land is badly mis-sized",
            fixed(misscaled * 100.0, 1)
        ),
        how,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Orientation;

    #[test]
    fn only_a_world_with_hardly_any_of_one_is_warned_of() {
        for fraction in [0.01, 0.5, 0.99] {
            assert_eq!(land_warning(fraction), None, "{fraction}");
        }
        assert!(land_warning(0.0099).unwrap().contains("any of it is land"));
        assert!(land_warning(0.9901).unwrap().contains("any of it is sea"));
    }

    #[test]
    fn numbers_are_written_as_the_standard_library_writes_them() {
        for i in 0..20_000_u32 {
            // Spread from nothing to over a hundred, and none half way.
            let value = f64::from(i) * std::f64::consts::PI / 500.0;
            for places in 1..4 {
                let want = format!("{value:.0$}", places as usize);
                assert_eq!(fixed(value, places), want, "{value} {places}");
            }
        }
        assert_eq!(fixed(0.0, 3), "0.000");
        assert_eq!(fixed(9.96, 1), "10.0");
        assert_eq!(fixed(1.05, 2), "1.05");
    }

    #[test]
    fn a_confidence_is_shown_cut_off() {
        assert!((two_places(0.599_9) - 0.59).abs() < 1e-12);
        assert!((two_places(1.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn a_confidence_has_a_word_and_its_reasons() {
        let first = |c| confidence_report(c, 0.0, None).remove(0);
        assert_eq!(first(0.9), "confidence high: 0.90 out of 1");
        assert_eq!(first(0.899), "confidence fair: 0.89 out of 1");
        assert_eq!(first(CONFIDENT), "confidence fair: 0.60 out of 1");
        assert_eq!(first(0.599), "confidence low: 0.59 out of 1");
        assert_eq!(confidence_report(1.0, 0.000_9, None).len(), 1);
        let said = confidence_report(0.2, 0.001, Some(Doubt::Ice));
        assert_eq!(said.len(), 3);
        assert!(said[1].starts_with("unsure: 0.1% of the globe"), "{said:?}");
        assert_eq!(
            said[2],
            "against it: pale areas may be ice on the sea or on land"
        );
    }

    fn said(tier: Tier) -> String {
        verdict(&Solution {
            orientation: Orientation::IDENTITY,
            score: Score {
                cut: 0.125,
                shape_excess: 0.25,
                misscaled: 0.0625,
            },
            tier,
        })
        .join("\n")
    }

    #[test]
    fn the_verdict_gives_the_scores_and_the_limits() {
        let usual = said(Tier::Usual);
        for part in [
            "12.5% of the map's cut",
            "stretched by 0.250",
            "6.2% of the land",
            "within the usual limits: at most 11% of the cut on land and 3% of the land",
        ] {
            assert!(usual.contains(part), "{part}: {usual}");
        }
        assert!(said(Tier::Wider).contains("loosened to 14.3% and 6%"));
        assert!(said(Tier::Any).contains("whatever the cut and the sizes"));
    }
}
