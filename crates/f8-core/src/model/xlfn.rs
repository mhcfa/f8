//! Canonical Excel 2010+ future/dynamic function tables (`_xlfn.` / `_xlfn._xlws.`)
//! and sheet-name token scanner mirroring `rust_xlsxwriter-0.102.0::Formula`.

use std::cmp::Ordering;

/// Sorted uppercase Excel 2010+ future/dynamic function names prefixed with `_xlfn.` (`+6` UTF-16 units)
/// by `rust_xlsxwriter-0.102.0::Formula::future_functions` (types 0 and 1).
pub(crate) const XLFN_FUTURE_FUNCTIONS: &[&str] = &[
    "ACOT",
    "ACOTH",
    "AGGREGATE",
    "ANCHORARRAY",
    "ARABIC",
    "ARRAYTOTEXT",
    "BASE",
    "BETA.DIST",
    "BETA.INV",
    "BINOM.DIST",
    "BINOM.DIST.RANGE",
    "BINOM.INV",
    "BITAND",
    "BITLSHIFT",
    "BITOR",
    "BITRSHIFT",
    "BITXOR",
    "BYCOL",
    "BYROW",
    "CEILING.MATH",
    "CEILING.PRECISE",
    "CHISQ.DIST",
    "CHISQ.DIST.RT",
    "CHISQ.INV",
    "CHISQ.INV.RT",
    "CHISQ.TEST",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "COMBINA",
    "CONCAT",
    "CONFIDENCE.NORM",
    "CONFIDENCE.T",
    "COT",
    "COTH",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "CSC",
    "CSCH",
    "DAYS",
    "DECIMAL",
    "DROP",
    "ERF.PRECISE",
    "ERFC.PRECISE",
    "EXPAND",
    "EXPON.DIST",
    "F.DIST",
    "F.DIST.RT",
    "F.INV",
    "F.INV.RT",
    "F.TEST",
    "FIELDVALUE",
    "FILTERXML",
    "FLOOR.MATH",
    "FLOOR.PRECISE",
    "FORECAST.ETS",
    "FORECAST.ETS.CONFINT",
    "FORECAST.ETS.SEASONALITY",
    "FORECAST.ETS.STAT",
    "FORECAST.LINEAR",
    "FORMULATEXT",
    "GAMMA",
    "GAMMA.DIST",
    "GAMMA.INV",
    "GAMMALN.PRECISE",
    "GAUSS",
    "HSTACK",
    "HYPGEOM.DIST",
    "IFNA",
    "IFS",
    "IMAGE",
    "IMCOSH",
    "IMCOT",
    "IMCSC",
    "IMCSCH",
    "IMSEC",
    "IMSECH",
    "IMSINH",
    "IMTAN",
    "ISFORMULA",
    "ISOMITTED",
    "ISOWEEKNUM",
    "LAMBDA",
    "LET",
    "LOGNORM.DIST",
    "LOGNORM.INV",
    "MAKEARRAY",
    "MAP",
    "MAXIFS",
    "MINIFS",
    "MODE.MULT",
    "MODE.SNGL",
    "MUNIT",
    "NEGBINOM.DIST",
    "NORM.DIST",
    "NORM.INV",
    "NORM.S.DIST",
    "NORM.S.INV",
    "NUMBERVALUE",
    "PDURATION",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "PERCENTRANK.EXC",
    "PERCENTRANK.INC",
    "PERMUTATIONA",
    "PHI",
    "POISSON.DIST",
    "PQSOURCE",
    "PYTHON_STR",
    "PYTHON_TYPE",
    "PYTHON_TYPENAME",
    "QUARTILE.EXC",
    "QUARTILE.INC",
    "QUERYSTRING",
    "RANDARRAY",
    "RANK.AVG",
    "RANK.EQ",
    "REDUCE",
    "RRI",
    "SCAN",
    "SEC",
    "SECH",
    "SEQUENCE",
    "SHEET",
    "SHEETS",
    "SINGLE",
    "SKEW.P",
    "SORTBY",
    "STDEV.P",
    "STDEV.S",
    "SWITCH",
    "T.DIST",
    "T.DIST.2T",
    "T.DIST.RT",
    "T.INV",
    "T.INV.2T",
    "T.TEST",
    "TAKE",
    "TEXTAFTER",
    "TEXTBEFORE",
    "TEXTJOIN",
    "TEXTSPLIT",
    "TOCOL",
    "TOROW",
    "UNICHAR",
    "UNICODE",
    "UNIQUE",
    "VALUETOTEXT",
    "VAR.P",
    "VAR.S",
    "VSTACK",
    "WEBSERVICE",
    "WEIBULL.DIST",
    "WRAPCOLS",
    "WRAPROWS",
    "XLOOKUP",
    "XMATCH",
    "XOR",
    "Z.TEST",
];

/// Sorted uppercase dynamic function names prefixed with `_xlfn._xlws.` (`+12` UTF-16 units)
/// by `rust_xlsxwriter-0.102.0::Formula::future_functions` (type 2).
pub(crate) const XLWS_FUTURE_FUNCTIONS: &[&str] = &["FILTER", "PY", "SORT"];

fn cmp_ascii_upper_entry(entry: &str, name: &str) -> Ordering {
    entry
        .bytes()
        .cmp(name.bytes().map(|b| b.to_ascii_uppercase()))
}

/// Returns the OpenXML future-function prefix (`""`, `"_xlfn."`, or `"_xlfn._xlws."`)
/// for `name` using ASCII case-insensitive matching.
#[must_use]
pub(crate) fn xlfn_function_prefix(name: &str) -> &'static str {
    if XLFN_FUTURE_FUNCTIONS
        .binary_search_by(|entry| cmp_ascii_upper_entry(entry, name))
        .is_ok()
    {
        "_xlfn."
    } else if XLWS_FUTURE_FUNCTIONS
        .binary_search_by(|entry| cmp_ascii_upper_entry(entry, name))
        .is_ok()
    {
        "_xlfn._xlws."
    } else {
        ""
    }
}

/// Returns `true` if `s` contains an uppercase `[A-Z0-9][A-Z0-9.]*(` token matching
/// [`XLFN_FUTURE_FUNCTIONS`] or [`XLWS_FUTURE_FUNCTIONS`].
///
/// Mirrors `rust_xlsxwriter-0.102.0::Formula::copy_escaped_formula`'s exact `char_indices()`
/// scanner (a strict superset of `escape_formula` because `.` cannot start a token, catching
/// `.FILTER(` as well as `Tax BASE(`, `aBASE(`, and multi-byte prefixes like `RésuméBASE(`).
#[must_use]
pub(crate) fn contains_future_function_call_token(s: &str) -> bool {
    let mut start_position = 0;
    let mut in_function = false;

    for (current_position, ch) in s.char_indices() {
        let is_function_start_char = ch.is_ascii_uppercase() || ch.is_ascii_digit();
        let is_function_char = is_function_start_char || ch == '.';

        if in_function {
            if !is_function_char {
                if ch == '(' {
                    let token = &s[start_position..current_position];
                    if !xlfn_function_prefix(token).is_empty() {
                        return true;
                    }
                }
                in_function = false;
            }
        } else if is_function_start_char {
            start_position = current_position;
            in_function = true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_future_function_tables_are_sorted_unique_and_disjoint() {
        assert_eq!(XLFN_FUTURE_FUNCTIONS.len(), 158);
        assert_eq!(XLWS_FUTURE_FUNCTIONS.len(), 3);

        for window in XLFN_FUTURE_FUNCTIONS.windows(2) {
            assert!(
                window[0] < window[1],
                "XLFN_FUTURE_FUNCTIONS out of order: {:?} >= {:?}",
                window[0],
                window[1]
            );
        }
        for window in XLWS_FUTURE_FUNCTIONS.windows(2) {
            assert!(
                window[0] < window[1],
                "XLWS_FUTURE_FUNCTIONS out of order: {:?} >= {:?}",
                window[0],
                window[1]
            );
        }
        for &name in XLWS_FUTURE_FUNCTIONS {
            assert!(
                XLFN_FUTURE_FUNCTIONS.binary_search(&name).is_err(),
                "{name} appears in both XLFN and XLWS tables"
            );
        }
    }

    #[test]
    fn test_xlfn_function_prefix_case_insensitivity() {
        assert_eq!(xlfn_function_prefix("XLOOKUP"), "_xlfn.");
        assert_eq!(xlfn_function_prefix("xlookup"), "_xlfn.");
        assert_eq!(xlfn_function_prefix("Stdev.S"), "_xlfn.");
        assert_eq!(xlfn_function_prefix("FILTER"), "_xlfn._xlws.");
        assert_eq!(xlfn_function_prefix("filter"), "_xlfn._xlws.");
        assert_eq!(xlfn_function_prefix("Sort"), "_xlfn._xlws.");
        assert_eq!(xlfn_function_prefix("py"), "_xlfn._xlws.");
        assert_eq!(xlfn_function_prefix("SUM"), "");
        assert_eq!(xlfn_function_prefix("sum"), "");
    }

    #[test]
    fn test_contains_future_function_call_token_parity() {
        for matching in [
            "Tax BASE(2024)",
            "Scenario FILTER(A)",
            "Sheet STDEV.S(1)",
            "aBASE(1)",
            "foo_SORT(1)",
            ".FILTER(A)",
            "a.XLOOKUP(1)",
            "RésuméBASE(1)",
            "Tax PY(1)",
            "BASE(",
        ] {
            assert!(
                contains_future_function_call_token(matching),
                "expected match for {matching:?}"
            );
        }

        for safe in [
            "Summary (Base)",
            "Summary (BASE)",
            "Summary (PY)",
            "Tax Base(2024)",
            "2024BASE(1)",
            "A.BASE(1)",
            "O'Brien (PY)",
            "My _xlfn. Sheet",
            "BASE",
            "FILTER",
            "base(1)",
        ] {
            assert!(
                !contains_future_function_call_token(safe),
                "expected no match for {safe:?}"
            );
        }
    }
}
