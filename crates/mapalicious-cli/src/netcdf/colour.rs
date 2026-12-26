//! The compiled-in colour maps, as `0xRRGGBB`.
//!
//! - viridis, by Nathaniel Smith, Stéfan van der Walt and Eric Firing, released
//!   as CC0 (<https://bids.github.io/colormap/>); matplotlib's 256 entries.
//! - blue-red is `ColorBrewer`'s 11-class `RdBu`, reversed. "This product
//!   includes color specifications and designs developed by Cynthia Brewer
//!   (<http://colorbrewer.org/>)", Apache License 2.0.
//! - okabe-ito is the palette of Masataka Okabe and Kei Ito, "Color Universal
//!   Design", made to be told apart by colour-blind readers. Its black is left
//!   out, being too like the background, and a grey put last.
//! - elevation is this project's own.

/// The colour a fraction of the way along a run of evenly spaced anchors.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a place among a few hundred anchors, and a mean of two bytes"
)]
fn along(anchors: &[u32], t: f64) -> [u8; 3] {
    let place = t.clamp(0.0, 1.0) * (anchors.len() - 1) as f64;
    let under = (place as usize).min(anchors.len() - 2);
    let part = place - under as f64;
    let [low, high] = [rgb(anchors[under]), rgb(anchors[under + 1])];
    std::array::from_fn(|k| {
        (f64::from(low[k]) * (1.0 - part) + f64::from(high[k]) * part).round() as u8
    })
}

fn rgb(colour: u32) -> [u8; 3] {
    let [_, red, green, blue] = colour.to_be_bytes();
    [red, green, blue]
}

pub(super) fn viridis(t: f64) -> [u8; 3] {
    along(&VIRIDIS, t)
}

pub(super) fn blue_red(t: f64) -> [u8; 3] {
    along(&BLUE_RED, t)
}

/// Deep water to shallow.
pub(super) fn sea(t: f64) -> [u8; 3] {
    along(&SEA, t)
}

/// Shore to summit.
pub(super) fn land(t: f64) -> [u8; 3] {
    along(&LAND, t)
}

/// The colours for categories and their names, the ones hardest to confuse
/// first.
const OKABE_ITO: [(u32, &str); 8] = [
    (0x00_72b2, "blue"),
    (0xe6_9f00, "orange"),
    (0x00_9e73, "bluish green"),
    (0xf0_e442, "yellow"),
    (0x56_b4e9, "sky blue"),
    (0xd5_5e00, "vermillion"),
    (0xcc_79a7, "reddish purple"),
    (0x99_9999, "grey"),
];

/// Colours that can be told apart, if not all as well as the first eight.
pub(super) const CLASS_COLOURS: usize = 3 * OKABE_ITO.len();

/// The colour of class `index` and what to call it: the palette, then darker and
/// then lighter shades of it, and then round again.
pub(super) fn class(index: usize) -> ([u8; 3], String) {
    let (colour, name) = OKABE_ITO[index % OKABE_ITO.len()];
    let colour = rgb(colour);
    match index % CLASS_COLOURS / OKABE_ITO.len() {
        0 => (colour, name.to_owned()),
        1 => (colour.map(|c| c / 2), format!("dark {name}")),
        _ => (colour.map(|c| c / 2 + 128), format!("light {name}")),
    }
}

const BLUE_RED: [u32; 11] = [
    0x05_3061, 0x21_66ac, 0x43_93c3, 0x92_c5de, 0xd1_e5f0, 0xf7_f7f7, 0xfd_dbc7, 0xf4_a582,
    0xd6_604d, 0xb2_182b, 0x67_001f,
];

const SEA: [u32; 4] = [0x08_1d58, 0x1d_4a87, 0x46_82b4, 0x96_c6e0];

const LAND: [u32; 5] = [0x3c_7d46, 0x96_aa5a, 0xc4_a464, 0x8b_6444, 0xf5_f5f5];

#[rustfmt::skip]
const VIRIDIS: [u32; 256] = [
    0x44_0154, 0x44_0256, 0x45_0457, 0x45_0559, 0x46_075a, 0x46_085c, 0x46_0a5d, 0x46_0b5e,
    0x47_0d60, 0x47_0e61, 0x47_1063, 0x47_1164, 0x47_1365, 0x48_1467, 0x48_1668, 0x48_1769,
    0x48_186a, 0x48_1a6c, 0x48_1b6d, 0x48_1c6e, 0x48_1d6f, 0x48_1f70, 0x48_2071, 0x48_2173,
    0x48_2374, 0x48_2475, 0x48_2576, 0x48_2677, 0x48_2878, 0x48_2979, 0x47_2a7a, 0x47_2c7a,
    0x47_2d7b, 0x47_2e7c, 0x47_2f7d, 0x46_307e, 0x46_327e, 0x46_337f, 0x46_3480, 0x45_3581,
    0x45_3781, 0x45_3882, 0x44_3983, 0x44_3a83, 0x44_3b84, 0x43_3d84, 0x43_3e85, 0x42_3f85,
    0x42_4086, 0x42_4186, 0x41_4287, 0x41_4487, 0x40_4588, 0x40_4688, 0x3f_4788, 0x3f_4889,
    0x3e_4989, 0x3e_4a89, 0x3e_4c8a, 0x3d_4d8a, 0x3d_4e8a, 0x3c_4f8a, 0x3c_508b, 0x3b_518b,
    0x3b_528b, 0x3a_538b, 0x3a_548c, 0x39_558c, 0x39_568c, 0x38_588c, 0x38_598c, 0x37_5a8c,
    0x37_5b8d, 0x36_5c8d, 0x36_5d8d, 0x35_5e8d, 0x35_5f8d, 0x34_608d, 0x34_618d, 0x33_628d,
    0x33_638d, 0x32_648e, 0x32_658e, 0x31_668e, 0x31_678e, 0x31_688e, 0x30_698e, 0x30_6a8e,
    0x2f_6b8e, 0x2f_6c8e, 0x2e_6d8e, 0x2e_6e8e, 0x2e_6f8e, 0x2d_708e, 0x2d_718e, 0x2c_718e,
    0x2c_728e, 0x2c_738e, 0x2b_748e, 0x2b_758e, 0x2a_768e, 0x2a_778e, 0x2a_788e, 0x29_798e,
    0x29_7a8e, 0x29_7b8e, 0x28_7c8e, 0x28_7d8e, 0x27_7e8e, 0x27_7f8e, 0x27_808e, 0x26_818e,
    0x26_828e, 0x26_828e, 0x25_838e, 0x25_848e, 0x25_858e, 0x24_868e, 0x24_878e, 0x23_888e,
    0x23_898e, 0x23_8a8d, 0x22_8b8d, 0x22_8c8d, 0x22_8d8d, 0x21_8e8d, 0x21_8f8d, 0x21_908d,
    0x21_918c, 0x20_928c, 0x20_928c, 0x20_938c, 0x1f_948c, 0x1f_958b, 0x1f_968b, 0x1f_978b,
    0x1f_988b, 0x1f_998a, 0x1f_9a8a, 0x1e_9b8a, 0x1e_9c89, 0x1e_9d89, 0x1f_9e89, 0x1f_9f88,
    0x1f_a088, 0x1f_a188, 0x1f_a187, 0x1f_a287, 0x20_a386, 0x20_a486, 0x21_a585, 0x21_a685,
    0x22_a785, 0x22_a884, 0x23_a983, 0x24_aa83, 0x25_ab82, 0x25_ac82, 0x26_ad81, 0x27_ad81,
    0x28_ae80, 0x29_af7f, 0x2a_b07f, 0x2c_b17e, 0x2d_b27d, 0x2e_b37c, 0x2f_b47c, 0x31_b57b,
    0x32_b67a, 0x34_b679, 0x35_b779, 0x37_b878, 0x38_b977, 0x3a_ba76, 0x3b_bb75, 0x3d_bc74,
    0x3f_bc73, 0x40_bd72, 0x42_be71, 0x44_bf70, 0x46_c06f, 0x48_c16e, 0x4a_c16d, 0x4c_c26c,
    0x4e_c36b, 0x50_c46a, 0x52_c569, 0x54_c568, 0x56_c667, 0x58_c765, 0x5a_c864, 0x5c_c863,
    0x5e_c962, 0x60_ca60, 0x63_cb5f, 0x65_cb5e, 0x67_cc5c, 0x69_cd5b, 0x6c_cd5a, 0x6e_ce58,
    0x70_cf57, 0x73_d056, 0x75_d054, 0x77_d153, 0x7a_d151, 0x7c_d250, 0x7f_d34e, 0x81_d34d,
    0x84_d44b, 0x86_d549, 0x89_d548, 0x8b_d646, 0x8e_d645, 0x90_d743, 0x93_d741, 0x95_d840,
    0x98_d83e, 0x9b_d93c, 0x9d_d93b, 0xa0_da39, 0xa2_da37, 0xa5_db36, 0xa8_db34, 0xaa_dc32,
    0xad_dc30, 0xb0_dd2f, 0xb2_dd2d, 0xb5_de2b, 0xb8_de29, 0xba_de28, 0xbd_df26, 0xc0_df25,
    0xc2_df23, 0xc5_e021, 0xc8_e020, 0xca_e11f, 0xcd_e11d, 0xd0_e11c, 0xd2_e21b, 0xd5_e21a,
    0xd8_e219, 0xda_e319, 0xdd_e318, 0xdf_e318, 0xe2_e418, 0xe5_e419, 0xe7_e419, 0xea_e51a,
    0xec_e51b, 0xef_e51c, 0xf1_e51d, 0xf4_e61e, 0xf6_e620, 0xf8_e621, 0xfb_e723, 0xfd_e725,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viridis_is_the_published_map() {
        for (t, want) in [
            (0.0, [0x44, 0x01, 0x54]),
            (0.25, [0x3b, 0x52, 0x8b]),
            (0.5, [0x21, 0x91, 0x8c]),
            (0.75, [0x5e, 0xc9, 0x62]),
            (1.0, [0xfd, 0xe7, 0x25]),
        ] {
            let got = viridis(t);
            // The quarters fall between entries, so allow a level or two.
            for (g, w) in got.iter().zip(want) {
                assert!(g.abs_diff(w) <= 2, "{t}: {got:?}, not {want:?}");
            }
        }
        assert_eq!(viridis(0.0), [0x44, 0x01, 0x54]);
        assert_eq!(viridis(1.0), [0xfd, 0xe7, 0x25]);
    }

    #[test]
    fn elevation_runs_from_the_deep_to_the_summits() {
        assert_eq!(sea(0.0), [8, 29, 88]);
        assert_eq!(sea(1.0), [150, 198, 224]);
        assert_eq!(land(0.0), [60, 125, 70]);
        assert_eq!(land(1.0), [245, 245, 245]);
    }

    #[test]
    fn anchors_are_joined_by_straight_lines() {
        let anchors = [0x00_0000, 0x64_c832, 0xff_ffff];
        assert_eq!(along(&anchors, 0.0), [0, 0, 0]);
        assert_eq!(along(&anchors, 0.25), [50, 100, 25]);
        assert_eq!(along(&anchors, 0.5), [100, 200, 50]);
        // Halfway from the middle to the end: 177.5, 227.5 and 152.5, up.
        assert_eq!(along(&anchors, 0.75), [178, 228, 153]);
        assert_eq!(along(&anchors, 1.0), [255, 255, 255]);
        // Beyond an end is the end.
        assert_eq!(along(&anchors, -1.0), [0, 0, 0]);
        assert_eq!(along(&anchors, 2.0), [255, 255, 255]);
    }

    #[test]
    fn classes_go_through_the_palette_and_its_shades() {
        assert_eq!(class(0), ([0, 114, 178], "blue".to_owned()));
        assert_eq!(class(7), ([153, 153, 153], "grey".to_owned()));
        assert_eq!(class(8), ([0, 57, 89], "dark blue".to_owned()));
        assert_eq!(class(16), ([128, 185, 217], "light blue".to_owned()));
        assert_eq!(class(24), class(0));
        let distinct: std::collections::HashSet<_> =
            (0..CLASS_COLOURS).map(|i| class(i).0).collect();
        assert_eq!(distinct.len(), CLASS_COLOURS);
    }
}
