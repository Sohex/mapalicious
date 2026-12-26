//! From stored numbers to values: missing markers, unsigned types and packing.

use netcdf_reader::{NcAttrValue, NcType, NcVariable};

/// The longest text taken from an attribute.
const MAX_TEXT: usize = 4096;

/// An attribute's text.
pub(super) fn text(var: &NcVariable, name: &str) -> Option<String> {
    let mut text = var.attribute(name)?.value.as_string()?;
    text.truncate(text.floor_char_boundary(MAX_TEXT));
    Some(text.trim_end_matches('\0').to_owned())
}

/// An attribute's numbers.
pub(super) fn numbers(var: &NcVariable, name: &str) -> Option<Vec<f64>> {
    var.attribute(name)?.value.as_f64_vec()
}

fn number(var: &NcVariable, name: &str) -> Option<f64> {
    numbers(var, name)?.first().copied()
}

pub(super) fn is_numeric(dtype: &NcType) -> bool {
    matches!(
        dtype,
        NcType::Byte
            | NcType::Short
            | NcType::Int
            | NcType::Int64
            | NcType::Float
            | NcType::Double
            | NcType::UByte
            | NcType::UShort
            | NcType::UInt
            | NcType::UInt64
    )
}

/// The value an unwritten cell holds when a variable names none. Bytes have no
/// such value by convention, since all of theirs are wanted.
fn default_fill(dtype: &NcType) -> Option<f64> {
    #[allow(
        clippy::cast_precision_loss,
        reason = "compared with values cast alike"
    )]
    match dtype {
        NcType::Short => Some(-32767.0),
        NcType::Int => Some(-2_147_483_647.0),
        NcType::Int64 => Some(-9_223_372_036_854_775_806_i64 as f64),
        NcType::Float | NcType::Double => Some(f64::from(9.969_21e36_f32)),
        NcType::UShort => Some(65535.0),
        NcType::UInt => Some(4_294_967_295.0),
        NcType::UInt64 => Some(18_446_744_073_709_551_614_u64 as f64),
        _ => None,
    }
}

/// What to add to a negative stored number of a signed type that `_Unsigned`
/// says is not one.
fn wrap_of(var: &NcVariable) -> f64 {
    let unsigned = text(var, "_Unsigned").is_some_and(|u| u.eq_ignore_ascii_case("true"));
    match var.dtype {
        NcType::Byte if unsigned => 256.0,
        NcType::Short if unsigned => 65536.0,
        NcType::Int if unsigned => 4_294_967_296.0,
        NcType::Int64 if unsigned => 18_446_744_073_709_551_616.0,
        _ => 0.0,
    }
}

fn same_type(attribute: &NcAttrValue, dtype: &NcType) -> bool {
    matches!(
        (attribute, dtype),
        (NcAttrValue::Bytes(_), NcType::Byte)
            | (NcAttrValue::Shorts(_), NcType::Short)
            | (NcAttrValue::Ints(_), NcType::Int)
            | (NcAttrValue::Int64s(_), NcType::Int64)
            | (NcAttrValue::Floats(_), NcType::Float)
            | (NcAttrValue::Doubles(_), NcType::Double)
            | (NcAttrValue::UBytes(_), NcType::UByte)
            | (NcAttrValue::UShorts(_), NcType::UShort)
            | (NcAttrValue::UInts(_), NcType::UInt)
            | (NcAttrValue::UInt64s(_), NcType::UInt64)
    )
}

/// How a variable's stored numbers are read.
#[derive(Debug)]
pub(super) struct Decoder {
    wrap: f64,
    /// Stored numbers meaning no data.
    missing: Vec<f64>,
    min: f64,
    max: f64,
    scale: f64,
    offset: f64,
}

impl Decoder {
    pub(super) fn new(var: &NcVariable) -> Self {
        let wrap = wrap_of(var);
        let unwrapped = |v: f64| if v < 0.0 { v + wrap } else { v };
        // A marker of another type, compared as the variable's own.
        #[allow(clippy::cast_possible_truncation, reason = "as the file's writer did")]
        let stored = |v: f64| match var.dtype {
            NcType::Float => f64::from(v as f32),
            _ => unwrapped(v),
        };

        let fill = numbers(var, "_FillValue");
        let default = default_fill(&var.dtype).filter(|_| fill.is_none() && wrap == 0.0);
        let missing = fill
            .into_iter()
            .chain(numbers(var, "missing_value"))
            .flatten()
            .chain(default)
            .map(stored)
            .collect();

        let scale = number(var, "scale_factor");
        let offset = number(var, "add_offset");
        let packed = scale.is_some() || offset.is_some();
        // Limits are on stored numbers. Some files give a packed variable limits
        // on the values instead, which their type shows.
        let limits = |name: &str| {
            let attribute = &var.attribute(name)?.value;
            if packed && !same_type(attribute, &var.dtype) {
                return None;
            }
            attribute.as_f64_vec()
        };
        let range = limits("valid_range").filter(|r| r.len() == 2);
        let min = range
            .as_ref()
            .map(|r| r[0])
            .or_else(|| limits("valid_min")?.first().copied());
        let max = range
            .as_ref()
            .map(|r| r[1])
            .or_else(|| limits("valid_max")?.first().copied());

        Self {
            wrap,
            missing,
            min: min.map_or(f64::NEG_INFINITY, stored),
            max: max.map_or(f64::INFINITY, stored),
            scale: scale.unwrap_or(1.0),
            offset: offset.unwrap_or(0.0),
        }
    }

    /// The value a stored number stands for, or `None` for no data. Markers and
    /// limits are compared before unpacking.
    pub(super) fn value(&self, stored: f64) -> Option<f64> {
        let stored = if stored < 0.0 {
            stored + self.wrap
        } else {
            stored
        };
        if self.missing.contains(&stored) || stored < self.min || stored > self.max {
            return None;
        }
        let value = stored * self.scale + self.offset;
        // NaN as stored, too.
        value.is_finite().then_some(value)
    }
}

#[cfg(test)]
mod tests {
    use netcdf_reader::NcAttribute;

    use super::*;

    fn variable(dtype: NcType, attributes: Vec<(&str, NcAttrValue)>) -> NcVariable {
        NcVariable {
            name: "v".to_owned(),
            dimensions: Vec::new(),
            dtype,
            attributes: attributes
                .into_iter()
                .map(|(name, value)| NcAttribute {
                    name: name.to_owned(),
                    value,
                })
                .collect(),
            data_offset: 0,
            _data_size: 0,
            is_record_var: false,
            record_size: 0,
        }
    }

    fn values(var: &NcVariable, stored: &[f64]) -> Vec<Option<f64>> {
        let decoder = Decoder::new(var);
        stored.iter().map(|&s| decoder.value(s)).collect()
    }

    #[test]
    fn a_type_with_no_fill_value_named_has_its_default() {
        for (dtype, fill) in [
            (NcType::Short, -32767.0),
            (NcType::Int, -2_147_483_647.0),
            // NC_FILL_INT64 and NC_FILL_UINT64, at the nearest f64.
            (NcType::Int64, -9_223_372_036_854_775_808.0),
            (NcType::Float, f64::from(f32::from_bits(0x7cf0_0000))),
            (NcType::Double, f64::from(f32::from_bits(0x7cf0_0000))),
            (NcType::UShort, 65535.0),
            (NcType::UInt, 4_294_967_295.0),
            (NcType::UInt64, 18_446_744_073_709_551_616.0),
        ] {
            let var = variable(dtype.clone(), Vec::new());
            assert_eq!(values(&var, &[fill, 1.0]), [None, Some(1.0)], "{dtype:?}");
        }
        for (dtype, kept) in [(NcType::Byte, -127.0), (NcType::UByte, 255.0)] {
            let var = variable(dtype, Vec::new());
            assert_eq!(values(&var, &[kept]), [Some(kept)]);
        }
    }

    #[test]
    fn a_named_fill_value_replaces_the_default() {
        let var = variable(
            NcType::Short,
            vec![("_FillValue", NcAttrValue::Shorts(vec![5]))],
        );
        assert_eq!(values(&var, &[5.0, -32767.0]), [None, Some(-32767.0)]);
    }

    #[test]
    fn what_is_not_finite_is_missing() {
        let var = variable(NcType::Double, Vec::new());
        assert_eq!(
            values(&var, &[f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0]),
            [None, None, None, Some(0.0)]
        );
    }

    #[test]
    fn a_marker_of_a_wider_type_is_compared_as_the_variables() {
        let var = variable(
            NcType::Float,
            vec![("missing_value", NcAttrValue::Doubles(vec![-999.9]))],
        );
        assert_eq!(values(&var, &[f64::from(-999.9_f32)]), [None]);
    }

    #[test]
    fn unsigned_types_wrap_round() {
        let yes = || vec![("_Unsigned", NcAttrValue::Chars("True".to_owned()))];
        for (dtype, top) in [
            (NcType::Byte, 255.0),
            (NcType::Short, 65535.0),
            (NcType::Int, 4_294_967_295.0),
            (NcType::Int64, 18_446_744_073_709_551_616.0),
        ] {
            let var = variable(dtype, yes());
            assert_eq!(
                values(&var, &[-1.0, 0.0, 1.0]),
                [Some(top), Some(0.0), Some(1.0)]
            );
        }
        // Not for a type that cannot be what it says, nor when it says otherwise.
        let var = variable(NcType::Float, yes());
        assert_eq!(values(&var, &[-1.0]), [Some(-1.0)]);
        let no = vec![("_Unsigned", NcAttrValue::Chars("false".to_owned()))];
        assert_eq!(values(&variable(NcType::Byte, no), &[-1.0]), [Some(-1.0)]);
    }

    #[test]
    fn limits_keep_their_ends() {
        let range = |attributes| values(&variable(NcType::Short, attributes), &[1., 2., 4., 5.]);
        let inside = [None, Some(2.0), Some(4.0), None];
        assert_eq!(
            range(vec![("valid_range", NcAttrValue::Shorts(vec![2, 4]))]),
            inside
        );
        assert_eq!(
            range(vec![
                ("valid_min", NcAttrValue::Shorts(vec![2])),
                ("valid_max", NcAttrValue::Shorts(vec![4])),
            ]),
            inside
        );
        // Not a pair, so not a range.
        let all = [Some(1.0), Some(2.0), Some(4.0), Some(5.0)];
        assert_eq!(
            range(vec![("valid_range", NcAttrValue::Shorts(vec![2]))]),
            all
        );
        // Unpacked, any type will do.
        assert_eq!(
            range(vec![("valid_range", NcAttrValue::Ints(vec![2, 4]))]),
            inside
        );
    }

    #[test]
    fn a_packed_variables_limits_are_on_stored_numbers_or_ignored() {
        let packed = |limit| {
            let var = variable(
                NcType::Short,
                vec![
                    ("scale_factor", NcAttrValue::Doubles(vec![10.0])),
                    ("valid_max", limit),
                ],
            );
            values(&var, &[3.0, 5.0])
        };
        assert_eq!(packed(NcAttrValue::Shorts(vec![3])), [Some(30.0), None]);
        assert_eq!(
            packed(NcAttrValue::Doubles(vec![3.0])),
            [Some(30.0), Some(50.0)]
        );
    }

    #[test]
    fn an_offset_alone_also_packs() {
        let var = variable(
            NcType::Short,
            vec![
                ("add_offset", NcAttrValue::Floats(vec![0.5])),
                ("valid_max", NcAttrValue::Floats(vec![3.0])),
            ],
        );
        assert_eq!(values(&var, &[5.0]), [Some(5.5)]);
    }

    #[test]
    fn long_text_is_cut_between_characters() {
        let long = format!("a{}", "é".repeat(MAX_TEXT));
        let var = variable(NcType::Byte, vec![("units", NcAttrValue::Chars(long))]);
        assert_eq!(text(&var, "units").unwrap().len(), MAX_TEXT - 1);
    }
}
