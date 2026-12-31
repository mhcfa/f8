//! Accounting typography and cell value formatting.

use std::iter::repeat_n;

use crate::model::error::ModelError;
use crate::model::format::{CurrencyCode, FormatPreset, MAX_DECIMAL_PRECISION};
use crate::model::theme::FormatDefaults;
use crate::value::{CellValue, Decimal15, DecimalRoundingMode, ExcelError};

/// Right-edge typography classification of a formatted numeric or date value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NumericRightEdge {
    /// Positive/zero number or valid ISO date whose Excel format mask reserves trailing `_)`.
    OpenForTrailingPad,
    /// Parenthesized negative number or `#NUM!` error fallback with no extra trailing `_)`.
    Closed,
}

/// Formatted numeric display string paired with typed right-edge alignment metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FormattedNumber {
    pub text: String,
    pub right_edge: NumericRightEdge,
}

/// Formats a cell value according to accounting rules and format presets.
#[must_use]
pub fn format_cell_value(
    value: &CellValue,
    format: Option<FormatPreset>,
    decimals: Option<u32>,
    currency: Option<CurrencyCode>,
) -> String {
    format_cell_value_with_unit(value, format, decimals, currency, None)
}

/// Formats a cell value according to accounting rules, format presets, and an optional numeric unit suffix.
///
/// Unit suffixes apply exclusively to finite non-`Date` `CellValue::Number` magnitudes (spliced before
/// negative accounting parenthesization); text, booleans, dates, errors, and empty cells ignore `unit`.
#[must_use]
pub fn format_cell_value_with_unit(
    value: &CellValue,
    format: Option<FormatPreset>,
    decimals: Option<u32>,
    currency: Option<CurrencyCode>,
    unit: Option<&str>,
) -> String {
    match value {
        CellValue::Number(n) => {
            format_accounting_number_detailed(*n, format, decimals, currency, unit).text
        }
        CellValue::Text(s) => s.clone(),
        CellValue::Boolean(b) => {
            if *b {
                "TRUE".to_string()
            } else {
                "FALSE".to_string()
            }
        }
        CellValue::Empty => String::new(),
        CellValue::Error(e) => e.as_str().to_string(),
    }
}

/// Resolves effective decimal precision by preferring an explicit `decimals` override,
/// otherwise falling back to the preset default in `format_defaults` when provided.
#[must_use]
pub(crate) fn resolve_effective_decimals(
    format: Option<FormatPreset>,
    decimals: Option<u32>,
    format_defaults: Option<&FormatDefaults>,
) -> Option<u32> {
    decimals.or_else(|| format.and_then(|f| format_defaults?.default_decimals(f)))
}

/// Validates decimal precision bounds and optional theme format defaults, then formats
/// a cell value according to accounting rules, format presets, and an optional numeric unit suffix.
///
/// Explicit `decimals` bounds are checked before `format_defaults.validate()`.
///
/// # Errors
/// Returns [`ModelError::DecimalPrecisionOutOfBounds`] if explicit `decimals` exceeds
/// [`MAX_DECIMAL_PRECISION`], or [`ModelError::ThemePrecisionOutOfBounds`] if any preset
/// default in `format_defaults` exceeds [`MAX_DECIMAL_PRECISION`].
pub fn format_cell_value_validated(
    value: &CellValue,
    format: Option<FormatPreset>,
    decimals: Option<u32>,
    currency: Option<CurrencyCode>,
    unit: Option<&str>,
    format_defaults: Option<&FormatDefaults>,
) -> Result<String, ModelError> {
    if let Some(d) = decimals
        && d > MAX_DECIMAL_PRECISION
    {
        return Err(ModelError::DecimalPrecisionOutOfBounds {
            decimals: d,
            max: MAX_DECIMAL_PRECISION,
        });
    }
    if let Some(defaults) = format_defaults {
        defaults.validate()?;
    }
    let effective_decimals = resolve_effective_decimals(format, decimals, format_defaults);
    Ok(format_cell_value_with_unit(
        value,
        format,
        effective_decimals,
        currency,
        unit,
    ))
}

/// Formats an accounting number with parentheses for negative values, commas, and currency/percent symbols.
#[must_use]
pub fn format_accounting_number(
    val: f64,
    format: Option<FormatPreset>,
    decimals: Option<u32>,
    currency: Option<CurrencyCode>,
) -> String {
    format_accounting_number_detailed(val, format, decimals, currency, None).text
}

const fn preset_scale_and_suffix(format: Option<FormatPreset>) -> (i32, &'static str) {
    match format {
        Some(FormatPreset::Percentage) => (2, "%"),
        Some(FormatPreset::Multiple) => (0, "x"),
        Some(FormatPreset::BasisPoints) => (0, " bps"),
        Some(FormatPreset::Currency)
        | Some(FormatPreset::Number)
        | Some(FormatPreset::Integer)
        | Some(FormatPreset::Text)
        | Some(FormatPreset::Date)
        | None => (0, ""),
    }
}

/// Returns `true` iff a finite numeric value formats to zero under `preset` and `decimals`
/// using Excel's 15-significant-digit half-away-from-zero rounding model.
#[must_use]
pub(crate) fn rounds_to_zero_under_preset(val: f64, preset: FormatPreset, decimals: u32) -> bool {
    if !val.is_finite() {
        return false;
    }
    let effective_decimals = match preset {
        FormatPreset::Date | FormatPreset::Text => return false,
        FormatPreset::Integer => 0,
        FormatPreset::Currency
        | FormatPreset::Number
        | FormatPreset::Percentage
        | FormatPreset::Multiple
        | FormatPreset::BasisPoints => decimals,
    };
    let (scale_exp10, _) = preset_scale_and_suffix(Some(preset));
    if scale_exp10 == 0 && val.abs() >= 0.5 {
        return false;
    }
    Decimal15::from_f64(val).is_none_or(|dec| {
        dec.round_scaled(
            scale_exp10,
            i64::from(effective_decimals),
            DecimalRoundingMode::HalfAway,
        )
        .is_none()
    })
}

pub(crate) fn format_accounting_number_detailed(
    val: f64,
    format: Option<FormatPreset>,
    decimals: Option<u32>,
    currency: Option<CurrencyCode>,
    unit: Option<&str>,
) -> FormattedNumber {
    if matches!(format, Some(FormatPreset::Date)) {
        return match crate::value::date::DateSerial::to_display_ymd(val) {
            Ok(dt) => FormattedNumber {
                text: format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day),
                right_edge: NumericRightEdge::OpenForTrailingPad,
            },
            Err(e) => FormattedNumber {
                text: e.as_str().to_string(),
                right_edge: NumericRightEdge::Closed,
            },
        };
    }

    if !val.is_finite() {
        return FormattedNumber {
            text: ExcelError::Num.as_str().to_string(),
            right_edge: NumericRightEdge::Closed,
        };
    }

    let (dec_u32, auto_trim_zero_tenths) = match format {
        Some(FormatPreset::Percentage) | Some(FormatPreset::Multiple) => {
            (decimals.unwrap_or(1), false)
        }
        Some(FormatPreset::BasisPoints)
        | Some(FormatPreset::Currency)
        | Some(FormatPreset::Number) => (decimals.unwrap_or(0), false),
        Some(FormatPreset::Integer) => (0, false),
        Some(FormatPreset::Text) | Some(FormatPreset::Date) | None => match decimals {
            Some(d) => (d, false),
            None => (1, true),
        },
    };

    let (scale_exp10, suffix) = preset_scale_and_suffix(format);

    let (int_digits, mut frac_digits) = round_scaled_decimal(val, scale_exp10, dec_u32);
    if auto_trim_zero_tenths && frac_digits == "0" {
        frac_digits.clear();
    }

    let is_non_zero =
        int_digits.bytes().any(|b| b != b'0') || frac_digits.bytes().any(|b| b != b'0');
    let is_neg = val < 0.0 && is_non_zero;

    let grouped_int = if matches!(format, Some(FormatPreset::Integer)) {
        int_digits
    } else {
        format_int_with_commas(int_digits)
    };
    let formatted_num = if frac_digits.is_empty() {
        grouped_int
    } else {
        format!("{grouped_int}.{frac_digits}")
    };

    let unit_str = unit.unwrap_or("");
    let text = match format {
        Some(FormatPreset::Currency) => {
            let sym = currency.unwrap_or_default().symbol();
            if is_neg {
                format!("({sym}{formatted_num}{unit_str})")
            } else {
                format!("{sym}{formatted_num}{unit_str}")
            }
        }
        Some(FormatPreset::Percentage)
        | Some(FormatPreset::Multiple)
        | Some(FormatPreset::BasisPoints) => {
            if is_neg {
                format!("({formatted_num}{suffix}{unit_str})")
            } else {
                format!("{formatted_num}{suffix}{unit_str}")
            }
        }
        Some(FormatPreset::Number)
        | Some(FormatPreset::Integer)
        | Some(FormatPreset::Text)
        | Some(FormatPreset::Date)
        | None => {
            if is_neg {
                format!("({formatted_num}{unit_str})")
            } else if unit_str.is_empty() {
                formatted_num
            } else {
                format!("{formatted_num}{unit_str}")
            }
        }
    };

    let right_edge = if is_neg {
        NumericRightEdge::Closed
    } else {
        NumericRightEdge::OpenForTrailingPad
    };

    FormattedNumber { text, right_edge }
}

fn format_int_with_commas(int_digits: String) -> String {
    if int_digits.len() <= 3 {
        return int_digits;
    }
    let bytes = int_digits.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, &b) in bytes.iter().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(char::from(b));
    }
    out
}

fn zero_frac(decimals: usize) -> String {
    repeat_n('0', decimals).collect()
}

fn round_scaled_decimal(val: f64, scale_exp10: i32, decimals: u32) -> (String, String) {
    let dec_usize = decimals as usize;
    let Some(dec) = Decimal15::from_f64(val) else {
        return ("0".to_string(), zero_frac(dec_usize));
    };
    let Some(rounded) = dec.round_scaled(
        scale_exp10,
        i64::from(decimals),
        DecimalRoundingMode::HalfAway,
    ) else {
        return ("0".to_string(), zero_frac(dec_usize));
    };

    let mantissa = rounded.coeff.to_string();
    let m = rounded.num_digits as usize;
    if rounded.top_exp10 >= 0 {
        let int_len = (rounded.top_exp10 + 1) as usize;
        if let (Some(int_part), Some(frac_prefix)) =
            (mantissa.get(..int_len), mantissa.get(int_len..))
            && !frac_prefix.is_empty()
        {
            let mut frac_digits = String::with_capacity(dec_usize);
            frac_digits.push_str(frac_prefix);
            frac_digits.extend(repeat_n('0', dec_usize.saturating_sub(frac_prefix.len())));
            (int_part.to_string(), frac_digits)
        } else {
            let mut int_digits = mantissa;
            int_digits.extend(repeat_n('0', int_len.saturating_sub(m)));
            (int_digits, zero_frac(dec_usize))
        }
    } else {
        let leading_zeros = (-rounded.top_exp10 - 1) as usize;
        let trailing_zeros = dec_usize.saturating_sub(leading_zeros + m);
        let mut frac_digits = String::with_capacity(dec_usize);
        frac_digits.extend(repeat_n('0', leading_zeros));
        frac_digits.push_str(&mantissa);
        frac_digits.extend(repeat_n('0', trailing_zeros));
        ("0".to_string(), frac_digits)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
mod tests {
    use super::*;
    use crate::value::error::ExcelError;

    #[test]
    fn test_format_cell_value_types() {
        assert_eq!(format_cell_value(&CellValue::Empty, None, None, None), "");
        assert_eq!(
            format_cell_value(&CellValue::Text("Revenue".into()), None, None, None),
            "Revenue"
        );
        assert_eq!(
            format_cell_value(&CellValue::Boolean(true), None, None, None),
            "TRUE"
        );
        assert_eq!(
            format_cell_value(&CellValue::Boolean(false), None, None, None),
            "FALSE"
        );
        assert_eq!(
            format_cell_value(&CellValue::Error(ExcelError::Div0), None, None, None),
            "#DIV/0!"
        );
    }

    #[test]
    fn test_format_accounting_number_presets() {
        // Currency positive and negative
        assert_eq!(
            format_accounting_number(
                1234.56,
                Some(FormatPreset::Currency),
                Some(2),
                Some(CurrencyCode::Usd)
            ),
            "$1,234.56"
        );
        assert_eq!(
            format_accounting_number(
                -1234.56,
                Some(FormatPreset::Currency),
                Some(2),
                Some(CurrencyCode::Usd)
            ),
            "($1,234.56)"
        );

        // Percentage
        assert_eq!(
            format_accounting_number(0.155, Some(FormatPreset::Percentage), Some(1), None),
            "15.5%"
        );
        assert_eq!(
            format_accounting_number(-0.05, Some(FormatPreset::Percentage), Some(2), None),
            "(5.00%)"
        );

        // Multiple
        assert_eq!(
            format_accounting_number(12.5, Some(FormatPreset::Multiple), Some(1), None),
            "12.5x"
        );

        // Basis Points (unscaled, matching Excel #,##0" bps" mask)
        assert_eq!(
            format_accounting_number(75.0, Some(FormatPreset::BasisPoints), Some(0), None),
            "75 bps"
        );
        assert_eq!(
            format_accounting_number(-25.0, Some(FormatPreset::BasisPoints), Some(0), None),
            "(25 bps)"
        );
        assert_eq!(
            format_accounting_number(187.5, Some(FormatPreset::BasisPoints), Some(1), None),
            "187.5 bps"
        );
        assert_eq!(
            format_accounting_number(1250.0, Some(FormatPreset::BasisPoints), Some(0), None),
            "1,250 bps"
        );
        assert_eq!(
            format_accounting_number(0.0, Some(FormatPreset::BasisPoints), Some(0), None),
            "0 bps"
        );
        assert_eq!(
            format_accounting_number(0.0085, Some(FormatPreset::BasisPoints), Some(0), None),
            "0 bps"
        );

        // Default number
        assert_eq!(
            format_accounting_number(1000000.0, Some(FormatPreset::Number), Some(0), None),
            "1,000,000"
        );
        assert_eq!(format_accounting_number(-42.0, None, None, None), "(42)");

        // Integer preset (no commas even for large numbers or negatives)
        assert_eq!(
            format_accounting_number(2029.0, Some(FormatPreset::Integer), None, None),
            "2029"
        );
        assert_eq!(
            format_accounting_number(1000000.0, Some(FormatPreset::Integer), None, None),
            "1000000"
        );
        assert_eq!(
            format_accounting_number(-42.0, Some(FormatPreset::Integer), None, None),
            "(42)"
        );

        // Currency default decimals (0)
        assert_eq!(
            format_accounting_number(1250.0, Some(FormatPreset::Currency), None, None),
            "$1,250"
        );

        // Date preset (ISO YYYY-MM-DD, 1900-01-00 display parity, and out-of-bounds error)
        assert_eq!(
            format_accounting_number(0.0, Some(FormatPreset::Date), None, None),
            "1900-01-00"
        );
        assert_eq!(
            format_accounting_number(45657.0, Some(FormatPreset::Date), None, None),
            "2024-12-31"
        );
        assert_eq!(
            format_accounting_number(-1.0, Some(FormatPreset::Date), None, None),
            "#NUM!"
        );

        // Number preset always uses commas; Integer preset omits commas
        assert_eq!(
            format_accounting_number(2029.0, Some(FormatPreset::Number), Some(0), None),
            "2,029"
        );
        assert_eq!(format_accounting_number(1999.0, None, None, None), "1,999");
        assert_eq!(
            format_accounting_number(2024.5, Some(FormatPreset::Number), Some(1), None),
            "2,024.5"
        );

        // Near-zero negative values rounding to zero at target decimal precision
        assert_eq!(
            format_accounting_number(-0.05, Some(FormatPreset::Currency), Some(0), None),
            "$0"
        );
        assert_eq!(
            format_accounting_number(-0.001, Some(FormatPreset::Number), Some(2), None),
            "0.00"
        );
    }

    #[test]
    fn test_typed_unit_suffix_and_numeric_right_edge() {
        // Positive, negative, and near-zero negative numbers splice unit before parenthesization
        let pos = format_accounting_number_detailed(
            115.0,
            Some(FormatPreset::Currency),
            Some(1),
            Some(CurrencyCode::Usd),
            Some("M"),
        );
        assert_eq!(
            pos,
            FormattedNumber {
                text: "$115.0M".to_string(),
                right_edge: NumericRightEdge::OpenForTrailingPad,
            }
        );

        let neg = format_accounting_number_detailed(
            -50.0,
            Some(FormatPreset::Currency),
            Some(1),
            Some(CurrencyCode::Usd),
            Some("M"),
        );
        assert_eq!(
            neg,
            FormattedNumber {
                text: "($50.0M)".to_string(),
                right_edge: NumericRightEdge::Closed,
            }
        );

        let near_zero = format_accounting_number_detailed(
            -0.01,
            Some(FormatPreset::Currency),
            Some(0),
            Some(CurrencyCode::Usd),
            Some("M"),
        );
        assert_eq!(
            near_zero,
            FormattedNumber {
                text: "$0M".to_string(),
                right_edge: NumericRightEdge::OpenForTrailingPad,
            }
        );

        // Dates and non-finite numbers ignore unit and report typed right_edge
        assert_eq!(
            format_accounting_number_detailed(
                45657.0,
                Some(FormatPreset::Date),
                None,
                None,
                Some("M"),
            ),
            FormattedNumber {
                text: "2024-12-31".to_string(),
                right_edge: NumericRightEdge::OpenForTrailingPad,
            }
        );
        assert_eq!(
            format_accounting_number_detailed(
                -1.0,
                Some(FormatPreset::Date),
                None,
                None,
                Some("M"),
            ),
            FormattedNumber {
                text: "#NUM!".to_string(),
                right_edge: NumericRightEdge::Closed,
            }
        );
        assert_eq!(
            format_accounting_number_detailed(
                f64::NAN,
                Some(FormatPreset::Number),
                Some(1),
                None,
                Some("M"),
            ),
            FormattedNumber {
                text: "#NUM!".to_string(),
                right_edge: NumericRightEdge::Closed,
            }
        );

        // Non-numeric CellValue variants ignore unit (never corrupting text ending in ')')
        assert_eq!(
            format_cell_value_with_unit(
                &CellValue::Text("Revenue (Net)".into()),
                None,
                None,
                None,
                Some("M"),
            ),
            "Revenue (Net)"
        );
        assert_eq!(
            format_cell_value_with_unit(
                &CellValue::Error(ExcelError::Div0),
                Some(FormatPreset::Currency),
                Some(1),
                None,
                Some("M"),
            ),
            "#DIV/0!"
        );
        assert_eq!(
            format_cell_value_with_unit(&CellValue::Boolean(true), None, None, None, Some("M")),
            "TRUE"
        );
        assert_eq!(
            format_cell_value_with_unit(&CellValue::Empty, None, None, None, Some("M")),
            ""
        );
    }

    #[test]
    fn test_rounds_to_zero_under_preset_boundaries() {
        assert!(rounds_to_zero_under_preset(
            0.0,
            FormatPreset::BasisPoints,
            0
        ));
        assert!(rounds_to_zero_under_preset(
            -0.0,
            FormatPreset::BasisPoints,
            0
        ));
        assert!(rounds_to_zero_under_preset(
            0.005506,
            FormatPreset::BasisPoints,
            0
        ));
        assert!(rounds_to_zero_under_preset(
            -0.4999,
            FormatPreset::BasisPoints,
            0
        ));
        assert!(!rounds_to_zero_under_preset(
            0.499_999_999_999_999_94,
            FormatPreset::BasisPoints,
            0
        ));
        assert!(!rounds_to_zero_under_preset(
            0.5,
            FormatPreset::BasisPoints,
            0
        ));
        assert!(!rounds_to_zero_under_preset(
            -0.5,
            FormatPreset::BasisPoints,
            0
        ));
        assert!(rounds_to_zero_under_preset(
            0.0499,
            FormatPreset::BasisPoints,
            1
        ));
        assert!(!rounds_to_zero_under_preset(
            0.05,
            FormatPreset::BasisPoints,
            1
        ));
        assert!(rounds_to_zero_under_preset(
            0.0004,
            FormatPreset::Percentage,
            1
        ));
        assert!(!rounds_to_zero_under_preset(
            0.0005,
            FormatPreset::Percentage,
            1
        ));
        assert!(rounds_to_zero_under_preset(0.49, FormatPreset::Integer, 2));
        assert!(!rounds_to_zero_under_preset(0.5, FormatPreset::Integer, 2));
        assert!(!rounds_to_zero_under_preset(0.0, FormatPreset::Date, 0));
        assert!(!rounds_to_zero_under_preset(0.0, FormatPreset::Text, 0));
        assert!(!rounds_to_zero_under_preset(
            f64::NAN,
            FormatPreset::BasisPoints,
            0
        ));
        assert!(!rounds_to_zero_under_preset(
            f64::INFINITY,
            FormatPreset::BasisPoints,
            0
        ));
    }

    #[test]
    fn test_format_cell_value_validated_bounds_and_defaults() {
        // Boundary precision 14 succeeds with unit
        assert_eq!(
            format_cell_value_validated(
                &CellValue::Number(1.0),
                Some(FormatPreset::Number),
                Some(14),
                None,
                Some("M"),
                None,
            )
            .unwrap(),
            "1.00000000000000M"
        );

        // Explicit precision 15 fails with DecimalPrecisionOutOfBounds
        assert_eq!(
            format_cell_value_validated(
                &CellValue::Number(1.0),
                Some(FormatPreset::Number),
                Some(15),
                None,
                Some("M"),
                None,
            ),
            Err(ModelError::DecimalPrecisionOutOfBounds {
                decimals: 15,
                max: MAX_DECIMAL_PRECISION,
            })
        );

        // Invalid FormatDefaults fails with ThemePrecisionOutOfBounds
        let bad_defaults = FormatDefaults {
            currency_decimals: 15,
            ..FormatDefaults::default()
        };
        assert_eq!(
            format_cell_value_validated(
                &CellValue::Number(1.0),
                Some(FormatPreset::Currency),
                None,
                Some(CurrencyCode::Usd),
                None,
                Some(&bad_defaults),
            ),
            Err(ModelError::ThemePrecisionOutOfBounds {
                preset: FormatPreset::Currency,
                decimals: 15,
                max: MAX_DECIMAL_PRECISION,
            })
        );

        // Precedence: explicit precision check fires before FormatDefaults validation
        assert_eq!(
            format_cell_value_validated(
                &CellValue::Number(1.0),
                Some(FormatPreset::Currency),
                Some(15),
                Some(CurrencyCode::Usd),
                None,
                Some(&bad_defaults),
            ),
            Err(ModelError::DecimalPrecisionOutOfBounds {
                decimals: 15,
                max: MAX_DECIMAL_PRECISION,
            })
        );

        // Valid FormatDefaults fallback + unit
        let custom_defaults = FormatDefaults {
            currency_decimals: 2,
            ..FormatDefaults::default()
        };
        assert_eq!(
            format_cell_value_validated(
                &CellValue::Number(-42.5),
                Some(FormatPreset::Currency),
                None,
                Some(CurrencyCode::Usd),
                Some("M"),
                Some(&custom_defaults),
            )
            .unwrap(),
            "($42.50M)"
        );

        // Explicit decimals override FormatDefaults
        assert_eq!(
            format_cell_value_validated(
                &CellValue::Number(42.5),
                Some(FormatPreset::Currency),
                Some(1),
                Some(CurrencyCode::Usd),
                Some("B"),
                Some(&custom_defaults),
            )
            .unwrap(),
            "$42.5B"
        );
    }
}
