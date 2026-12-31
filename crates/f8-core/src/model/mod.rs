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

/// Returns the Unicode display width of `s` in Excel character units (UAX #11),
/// counting East Asian Wide/Fullwidth characters (e.g. CJK ideographs and fullwidth
/// punctuation) as `2` and Narrow/Halfwidth/Ambiguous characters (e.g. ASCII, `$`, `€`, `£`, `¥`)
/// as `1`.
#[inline]
#[must_use]
pub(crate) fn display_width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}
