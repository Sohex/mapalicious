//! The shape of one face's subdivision, as constants.
//!
//! Each face of the tetrahedron is cut into 256 small triangles. A vertex of
//! that mesh is named by three barycentric integers summing to [`N`], and placed
//! by the weights it gives the face's corners, normalised onto the sphere. The
//! weights were optimised by the Python (`optimised_face(16, 0.5)`). Permuting a
//! vertex's integers permutes its weights the same way, so the 153 vertices need
//! only 30 triples: those whose integers are in descending order.
//!
//! The table was printed from `fixtures/mesh/face_weights.npy`, keeping those
//! rows, each float in its shortest form that reads back bit for bit.

/// Sub-triangles along each side of a face.
pub(super) const N: u8 = 16;

#[rustfmt::skip]
pub(super) const ORBITS: [([u8; 3], [f64; 3]); 30] = [
    ([6, 5, 5], [0.359_345_956_424_461_8, 0.320_327_021_787_769_1, 0.320_327_021_787_769_1]),
    ([6, 6, 4], [0.360_609_230_627_640_6, 0.360_609_230_627_640_6, 0.278_781_538_744_718_84]),
    ([7, 5, 4], [0.398_881_827_610_18, 0.321_857_835_520_579_84, 0.279_260_336_869_240_2]),
    ([7, 6, 3], [0.402_945_873_582_637_84, 0.364_365_770_933_202_77, 0.232_688_355_484_159_56]),
    ([7, 7, 2], [0.411_322_113_422_248_67, 0.411_322_113_422_248_67, 0.177_355_773_155_502_7]),
    ([8, 4, 4], [0.438_876_402_150_190_14, 0.280_561_798_924_904_9, 0.280_561_798_924_904_9]),
    ([8, 5, 3], [0.442_047_611_600_889_6, 0.324_682_995_970_313, 0.233_269_392_428_797_38]),
    ([8, 6, 2], [0.451_968_601_285_386_85, 0.370_464_153_213_893_25, 0.177_567_245_500_719_73]),
    ([8, 7, 1], [0.470_093_361_927_048_8, 0.424_586_730_851_906_57, 0.105_319_907_221_044_67]),
    ([8, 8, 0], [0.5, 0.5, 0.0]),
    ([9, 4, 3], [0.483_652_287_936_866_27, 0.282_192_798_858_338_5, 0.234_154_913_204_795_23]),
    ([9, 5, 2], [0.493_759_256_910_849_7, 0.328_139_441_947_155, 0.178_101_301_141_995_3]),
    ([9, 6, 1], [0.516_003_097_272_499_3, 0.378_412_974_546_707_25, 0.105_583_928_180_793_44]),
    ([9, 7, 0], [0.556_072_937_026_960_5, 0.443_927_062_973_039_5, 0.0]),
    ([10, 3, 3], [0.530_760_136_773_270_3, 0.234_619_931_613_364_92, 0.234_619_931_613_364_92]),
    ([10, 4, 2], [0.538_455_507_689_027_4, 0.282_942_916_515_327_6, 0.178_601_575_795_644_92]),
    ([10, 5, 1], [0.563_485_056_461_857_9, 0.330_520_941_467_082_1, 0.105_994_002_071_060_06]),
    ([10, 6, 0], [0.613_350_602_827_998_1, 0.386_649_397_172_001_75, 0.0]),
    ([11, 3, 2], [0.588_800_141_103_758_3, 0.232_965_896_735_567_42, 0.178_233_962_160_674_36]),
    ([11, 4, 1], [0.613_939_916_982_324_2, 0.279_802_803_084_779_1, 0.106_257_279_932_896_67]),
    ([11, 5, 0], [0.672_948_943_400_139_9, 0.327_051_056_599_860_06, 0.0]),
    ([12, 2, 2], [0.649_898_806_939_470_7, 0.175_050_596_530_264_67, 0.175_050_596_530_264_67]),
    ([12, 3, 1], [0.669_321_403_216_766_1, 0.224_955_334_919_316_93, 0.105_723_261_863_916_87]),
    ([12, 4, 0], [0.735_709_274_159_386_5, 0.264_290_725_840_613_5, 0.0]),
    ([13, 2, 1], [0.733_123_425_321_442, 0.164_061_844_814_282_76, 0.102_814_729_864_275_16]),
    ([13, 3, 0], [0.801_797_344_379_910_5, 0.198_202_655_620_089_65, 0.0]),
    ([14, 1, 1], [0.813_689_609_575_348_2, 0.093_155_195_212_325_93, 0.093_155_195_212_325_93]),
    ([14, 2, 0], [0.870_032_018_545_430_2, 0.129_967_981_454_569_78, 0.0]),
    ([15, 1, 0], [0.937_345_535_411_928_9, 0.062_654_464_588_071_07, 0.0]),
    ([16, 0, 0], [1.0, 0.0, 0.0]),
];

/// The corner weights at barycentric integers `ijk`, given those at the same
/// integers in descending order. Permuting the integers permutes the weights.
pub(super) fn arrange(ijk: [u8; 3], descending: impl Fn([u8; 3]) -> [f64; 3]) -> [f64; 3] {
    let mut sorted = ijk;
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    let weights = descending(sorted);
    // Equal integers have equal weights, so any position holding one will do.
    ijk.map(|c| {
        let at = sorted.iter().position(|&s| s == c);
        weights[at.expect("sorting keeps every integer")]
    })
}

/// The corner weights of the mesh vertex with barycentric integers `ijk`, which
/// sum to [`N`].
pub(super) fn weights(ijk: [u8; 3]) -> [f64; 3] {
    arrange(ijk, |sorted| {
        let (_, orbit) = ORBITS
            .iter()
            .find(|(key, _)| *key == sorted)
            .expect("every triple summing to N has its orbit listed");
        *orbit
    })
}

#[cfg(test)]
#[path = "../../tests/support/mod.rs"]
pub(crate) mod support;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_to_the_python_mesh_bit_for_bit() {
        let ijk = support::read_i32("mesh/face_vertices_ijk.npy");
        let want = support::read_f64("mesh/face_weights.npy");
        assert_eq!(ijk.shape, [153, 3]);
        assert_eq!(want.shape, [153, 3]);
        for (v, w) in ijk
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .zip(want.data.as_chunks::<3>().0)
        {
            let v = v.map(|c| u8::try_from(c).unwrap());
            assert_eq!(weights(v).map(f64::to_bits), w.map(f64::to_bits), "{v:?}");
        }
    }

    /// The claim the table rests on, on the Python's own numbers.
    #[test]
    fn the_python_mesh_is_symmetric() {
        let ijk = support::read_i32("mesh/face_vertices_ijk.npy");
        let w = support::read_f64("mesh/face_weights.npy");
        let mesh: std::collections::HashMap<[i32; 3], [f64; 3]> = ijk
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .copied()
            .zip(w.data.as_chunks::<3>().0.iter().copied())
            .collect();
        assert_eq!(mesh.len(), 153);
        for (v, w) in &mesh {
            for p in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
                let other = mesh[&p.map(|m| v[m])];
                assert_eq!(
                    other.map(f64::to_bits),
                    p.map(|m| w[m].to_bits()),
                    "{v:?} {p:?}"
                );
            }
        }
    }

    #[test]
    fn the_table_lists_each_orbit_once_and_is_well_formed() {
        let mut keys = std::collections::HashSet::new();
        for (key, w) in ORBITS {
            assert!(key[0] >= key[1] && key[1] >= key[2], "{key:?}");
            assert_eq!(key.iter().sum::<u8>(), N);
            assert!(keys.insert(key), "{key:?} twice");
            // Corners stay put and edge vertices stay on their edge.
            for m in 0..3 {
                assert!(
                    if key[m] == 0 { w[m] == 0.0 } else { w[m] > 0.0 },
                    "{key:?}"
                );
                for k in 0..3 {
                    assert!(
                        key[m] != key[k] || w[m].to_bits() == w[k].to_bits(),
                        "{key:?}"
                    );
                }
            }
            assert!((w.iter().sum::<f64>() - 1.0).abs() < 1e-15, "{key:?}");
        }
        // The partitions of 16 into at most three parts.
        assert_eq!(keys.len(), 30);
    }
}
