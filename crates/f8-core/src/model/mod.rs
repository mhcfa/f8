pub mod conditional_format;
pub mod error;
pub mod format;
pub mod id;
pub mod manifest;
pub mod print;
pub mod table;
pub mod theme;
pub(crate) mod xlfn;

use unicode_width::UnicodeWidthStr;

pub use conditional_format::{
    CellComparisonOp, ConditionalFormatRule, ConditionalFormatSpec, DiscreteFormatStyle,
    MAX_EXCEL_FORMULA_STRING_UTF16, ScaleAnchor, ScaleAnchorSlot, ScaleDirection, SemanticTone,
    ThresholdValue, ToneStyleMode,
};
pub use error::ModelError;
pub use format::{CurrencyCode, FormatPreset, MAX_DECIMAL_PRECISION, SemanticStyle, Shade};
pub use id::{ColId, RowId, SheetId, TableId};
pub use manifest::{
    BandSpec, DEFAULT_HORIZONTAL_TABLE_GAP, DEFAULT_VERTICAL_TABLE_GAP, FreezePanes, LaneSpec,
    MAX_EXCEL_COLUMNS, MAX_EXCEL_ROWS, MAX_GRID_COL_WIDTH, MIN_GRID_COL_WIDTH, ProjectManifest,
    SheetLayoutSpec, SheetSpec,
};
pub use print::{
    HeaderFooterSection, HeaderFooterSpec, HeaderFooterZone, MAX_EXCEL_HEADER_FOOTER_UTF16,
    MAX_EXCEL_PAGE_BREAKS, PRINT_HEADER_FOOTER_FONT_SIZE, PRINT_MARGIN_BOTTOM, PRINT_MARGIN_FOOTER,
    PRINT_MARGIN_HEADER, PRINT_MARGIN_LEFT, PRINT_MARGIN_RIGHT, PRINT_MARGIN_TOP, PageOrientation,
    PaperSize, PrintFitMode, SheetPrintSpec, compile_header_footer, validate_header_footer_spec,
};
pub use table::{
    AxisRole, CellInput, ColumnSpec, DataColumnSpec, DataRowSpec, DetailedCellInput,
    MAX_EXCEL_CELL_STRING_UTF16, MAX_EXCEL_NOTE_UTF16, RowSpec, SectionHeaderRowSpec, TableSpec,
    ValueLiteral, validate_tables,
};
pub use theme::{
    BorderStyle, BordersConfig, ConditionalFormatThemeConfig, FormatDefaults,
    MAX_CHAR_WIDTH_MULTIPLIER, MAX_COL_PADDING, MAX_EXCEL_FONT_FAMILY_UTF16, MAX_THEME_COL_WIDTH,
    MAX_THEME_FONT_SIZE, MIN_CHAR_WIDTH_MULTIPLIER, MIN_COL_PADDING, MIN_THEME_COL_WIDTH,
    MIN_THEME_FONT_SIZE, MetricsConfig, NumberFormatsConfig, PaletteConfig, Theme, ThemeSpec,
    ToneStyle, TypographyConfig,
};

/// Normalizes IEEE-754 negative zero (`-0.0`) to canonical positive zero (`0.0`).
#[inline]
#[must_use]
pub fn normalize_zero(val: f64) -> f64 {
    if val == 0.0 { 0.0 } else { val }
}

/// Returns `true` if `word` (with `int_digits` leading ASCII digits) has the form `[0-9]+[eE][0-9]+`.
pub(crate) fn is_unsigned_sci_word(word: &str, int_digits: usize) -> bool {
    matches!(word.as_bytes().get(int_digits), Some(b'e' | b'E'))
        && word
            .as_bytes()
            .get(int_digits + 1..)
            .is_some_and(|rest| !rest.is_empty() && rest.iter().all(u8::is_ascii_digit))
}

/// Returns the Unicode display width of `s` in Excel character units (UAX #11),
/// counting East Asian Wide/Fullwidth characters (e.g. CJK ideographs and fullwidth
/// punctuation) as `2` and Narrow/Halfwidth/Ambiguous characters (e.g. ASCII, `$`, `€`, `£`, `¥`)
/// as `1`.
#[inline]
#[must_use]
pub(crate) fn display_width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Returns `true` when `s` contains any line-break character (`\n` or `\r`).
#[inline]
#[must_use]
pub(crate) fn contains_line_break(s: &str) -> bool {
    s.contains(['\n', '\r'])
}

/// Zero-allocation iterator splitting a string on `\r\n`, `\n`, and standalone `\r` line breaks
/// while preserving empty segments (yielding `[""]` for `""`).
#[derive(Debug, Clone)]
pub(crate) struct LineBreakSplit<'a> {
    remaining: Option<&'a str>,
}

impl<'a> Iterator for LineBreakSplit<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        let rem = self.remaining?;
        if let Some(pos) = rem.find(['\n', '\r']) {
            let Some((line, after)) = rem.split_at_checked(pos) else {
                self.remaining = None;
                return Some(rem);
            };
            let rest = after
                .strip_prefix("\r\n")
                .or_else(|| after.strip_prefix('\n'))
                .or_else(|| after.strip_prefix('\r'))
                .unwrap_or(after);
            self.remaining = Some(rest);
            Some(line)
        } else {
            self.remaining = None;
            Some(rem)
        }
    }
}

/// Splits `s` into lines delimited by `\r\n`, `\n`, or standalone `\r`.
#[inline]
#[must_use]
pub(crate) fn split_line_breaks(s: &str) -> LineBreakSplit<'_> {
    LineBreakSplit { remaining: Some(s) }
}

/// Returns the maximum UAX #11 display width across all line-break-delimited lines of `s`.
#[inline]
#[must_use]
pub(crate) fn max_line_display_width(s: &str) -> usize {
    split_line_breaks(s).map(display_width).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_line_break_helpers_cover_crlf_lf_cr_empty_and_cjk() {
        assert!(!contains_line_break(""));
        assert!(!contains_line_break("Single Line"));
        assert!(contains_line_break("a\nb"));
        assert!(contains_line_break("a\rb"));
        assert!(contains_line_break("a\r\nb"));

        fn split(s: &str) -> Vec<&str> {
            split_line_breaks(s).collect()
        }
        assert_eq!(split(""), vec![""]);
        assert_eq!(split("Revenue"), vec!["Revenue"]);
        assert_eq!(split("\r\n"), vec!["", ""]);
        assert_eq!(split("\n"), vec!["", ""]);
        assert_eq!(split("\r"), vec!["", ""]);
        assert_eq!(split("\n\r"), vec!["", "", ""]);
        assert_eq!(split("\r\r"), vec!["", "", ""]);
        assert_eq!(split("Line 1\rLine 2"), vec!["Line 1", "Line 2"]);
        assert_eq!(
            split("Revenue\r\n($ in millions)"),
            vec!["Revenue", "($ in millions)"]
        );
        assert_eq!(split("a\n\rb"), vec!["a", "", "b"]);

        assert_eq!(max_line_display_width(""), 0);
        assert_eq!(max_line_display_width("Revenue\n($M)"), 7);
        assert_eq!(max_line_display_width("Revenue\r\n($ in millions)"), 15);
        assert_eq!(max_line_display_width("Line 1\rLine 22"), 7);
        assert_eq!(max_line_display_width("売上高\r\n(百万円)"), 8);
        assert_eq!(max_line_display_width("売上高\r(USD)"), 6);
    }
}
