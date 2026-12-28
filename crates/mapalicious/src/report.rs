//! What is said of a detected mask and of a solution: the command line and the
//! web page say the same.

use crate::{
    CONFIDENT, Doubt, DymaxionSolution, MissizedOf, Priority, Score, SearchOptions, Solution,
    Swept, Tier,
};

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
        misscaled_patch,
    } = found.score;
    // Without noughts at the end of its decimals.
    let percent = |share: f64| {
        let shown = fixed(share * 100.0, 3);
        shown.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let (most_cut, most_wrong) = Tier::Usual.limits(found.max_missized);
    let of = match found.missized_of {
        MissizedOf::Land => "land",
        MissizedOf::Patch => "worst patch",
    };
    let asked = format!(
        "{}% of the cut on land and {}% of the {of} badly mis-sized",
        percent(most_cut),
        percent(most_wrong)
    );
    let usual = SearchOptions::default();
    let limits = if found.max_missized.to_bits() == usual.max_missized.to_bits()
        && found.missized_of == usual.missized_of
    {
        "the usual limits"
    } else {
        "the limits asked for"
    };
    let (cut_now, wrong_now) = found.tier.limits(found.max_missized);
    let how = match found.tier {
        Tier::Usual => format!("within {limits}: at most {asked}"),
        Tier::Wider => format!(
            "nothing was found within {limits}, at most {asked}, so they were loosened to {}% \
             and {}%",
            percent(cut_now),
            percent(wrong_now)
        ),
        Tier::Any => format!(
            "nothing was found within {limits}, at most {asked}, nor within loosened ones, so \
             this is the best found whatever the limits"
        ),
    };
    vec![
        format!("{}% of the map's cut is land", fixed(cut * 100.0, 1)),
        format!(
            "shapes on land are stretched by {} on average, 0 being true",
            fixed(shape_excess, 3)
        ),
        format!(
            "{}% of the land is badly mis-sized, and {}% of the worst patch the size of South \
             America",
            fixed(misscaled * 100.0, 1),
            fixed(misscaled_patch * 100.0, 1)
        ),
        how,
        match found.priority {
            Priority::Shapes => "true shapes first",
            Priority::Cuts => "fewest cuts first",
        }
        .to_owned(),
    ]
}

/// What a sweep found.
#[must_use]
pub fn sweep_report(found: &Swept) -> String {
    // A whole or a half degree, and no half west of Greenwich.
    #[allow(clippy::cast_possible_truncation, reason = "a longitude")]
    let halves = (found.meridian * 2.0) as i32;
    let half = if halves % 2 == 0 { "" } else { ".5" };
    let meridian = format!("{}{half}", halves / 2);
    let place = match found.join {
        Some(join) => format!("vertex at longitude {meridian}, join {join}"),
        None => format!("longitude {meridian} in the middle"),
    };
    format!(
        "{place}, {}% of the cut on land",
        fixed(found.cut * 100.0, 1)
    )
}

/// What the Dymaxion's search found.
#[must_use]
pub fn net_report(found: &DymaxionSolution) -> String {
    format!(
        "{}% of the cut on land, the net filling {}% of a page {} times as wide as tall",
        fixed(found.torn * 100.0, 1),
        fixed(found.fill * 100.0, 1),
        fixed(found.aspect, 2)
    )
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

    #[test]
    fn a_sweep_is_said_with_its_place_and_cut() {
        let swept = |meridian, join, cut| {
            sweep_report(&Swept {
                meridian,
                join,
                orientation: Orientation::IDENTITY,
                cut,
            })
        };
        assert_eq!(
            swept(-180.0, None, 0.0),
            "longitude -180 in the middle, 0.0% of the cut on land"
        );
        assert_eq!(
            swept(-7.0, None, 0.125),
            "longitude -7 in the middle, 12.5% of the cut on land"
        );
        assert_eq!(
            swept(89.5, Some(3), 0.2),
            "vertex at longitude 89.5, join 3, 20.0% of the cut on land"
        );
        assert_eq!(
            swept(12.0, Some(0), 1.0),
            "vertex at longitude 12, join 0, 100.0% of the cut on land"
        );
    }

    #[test]
    fn the_cut_of_a_sweep_is_written_as_the_standard_library_writes_it() {
        // Shares of the latitudes and longitudes a sweep samples, and of two
        // meridians, some of which are next to half way.
        let meridian = |k: u32| f64::from(k) / 720.0;
        let pairs =
            (0..=720).flat_map(|a| (0..=a).map(move |b| f64::midpoint(meridian(a), meridian(b))));
        for cut in (0..=1440).map(|k| f64::from(k) / 1440.0).chain(pairs) {
            let value = cut * 100.0;
            assert_eq!(fixed(value, 1), format!("{value:.1}"), "{cut}");
        }
    }

    #[test]
    fn a_net_is_said_with_its_cut_and_page() {
        let found = DymaxionSolution {
            orientation: Orientation::IDENTITY,
            net: crate::DymaxionNet::standard(),
            torn: 0.0925,
            fill: 0.5,
            aspect: 1.5,
        };
        assert_eq!(
            net_report(&found),
            "9.2% of the cut on land, the net filling 50.0% of a page 1.50 times as wide as tall"
        );
    }

    fn said(tier: Tier) -> String {
        said_of(tier, 0.03)
    }

    fn said_of(tier: Tier, max_missized: f64) -> String {
        said_as(tier, max_missized, MissizedOf::Land)
    }

    fn said_as(tier: Tier, max_missized: f64, missized_of: MissizedOf) -> String {
        verdict(&found(tier, max_missized, missized_of)).join("\n")
    }

    fn found(tier: Tier, max_missized: f64, missized_of: MissizedOf) -> Solution {
        Solution {
            max_missized,
            missized_of,
            priority: Priority::Shapes,
            frame: crate::Frame::Classic,
            orientation: Orientation::IDENTITY,
            score: Score {
                cut: 0.125,
                shape_excess: 0.25,
                misscaled: 0.0625,
                misscaled_patch: 0.1875,
            },
            tier,
        }
    }

    #[test]
    fn the_verdict_gives_the_scores_and_the_limits() {
        let usual = said(Tier::Usual);
        for part in [
            "12.5% of the map's cut",
            "stretched by 0.250",
            "6.2% of the land is badly mis-sized, and 18.8% of the worst patch the size of South \
             America",
            "within the usual limits: at most 11% of the cut on land and 3% of the land",
        ] {
            assert!(usual.contains(part), "{part}: {usual}");
        }
        assert!(said(Tier::Wider).contains("loosened to 14.3% and 6%"));
        assert!(said(Tier::Any).contains("best found whatever the limits"));
        // Another limit is named, and not called the usual one.
        for (limit, shown) in [
            (0.01, "1%"),
            (0.005, "0.5%"),
            (0.0125, "1.25%"),
            (0.1, "10%"),
        ] {
            let said = said_of(Tier::Usual, limit);
            let want = format!(
                "within the limits asked for: at most 11% of the cut on land and {shown} of"
            );
            assert!(said.contains(&want), "{said}");
        }
        let wider = said_of(Tier::Wider, 0.01);
        assert!(
            wider.contains("found within the limits asked for, at most"),
            "{wider}"
        );
        assert!(wider.contains("loosened to 14.3% and 2%"), "{wider}");
        let any = said_of(Tier::Any, 0.01);
        assert!(
            any.contains("limits asked for") && any.contains("and 1% of"),
            "{any}"
        );
    }

    /// A limit on the worst patch is named as one, and even at the default's
    /// number is not the usual limit.
    #[test]
    fn the_verdict_names_the_limit_that_applied() {
        // The line on the limits, which the priority's follows.
        let how = |said: String| said.lines().rev().nth(1).unwrap().to_owned();
        let patch = how(said_as(Tier::Usual, 0.03, MissizedOf::Patch));
        let want = "within the limits asked for: at most 11% of the cut on land and 3% of the \
                    worst patch badly mis-sized";
        assert!(patch.ends_with(want), "{patch}");
        let land = how(said(Tier::Usual));
        let want = "3% of the land badly mis-sized";
        assert!(land.ends_with(want), "{land}");
        let wider = how(said_as(Tier::Wider, 0.04, MissizedOf::Patch));
        assert!(wider.contains("4% of the worst patch badly"), "{wider}");
        assert!(wider.ends_with("loosened to 14.3% and 8%"), "{wider}");
    }

    /// In words that cannot be read as wanting cuts.
    #[test]
    fn the_verdict_names_the_priority() {
        for (priority, want) in [
            (Priority::Shapes, "true shapes first"),
            (Priority::Cuts, "fewest cuts first"),
        ] {
            let said = verdict(&Solution {
                priority,
                ..found(Tier::Usual, 0.03, MissizedOf::Land)
            });
            assert_eq!(said.last().unwrap(), want);
        }
    }
}
