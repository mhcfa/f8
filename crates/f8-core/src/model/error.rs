use thiserror::Error;

use super::conditional_format::{CellComparisonOp, ScaleAnchorSlot};
use super::format::{CurrencyCode, FormatPreset};
use super::id::{ColId, RowId, TableId};
use super::print::{HeaderFooterSection, HeaderFooterZone};

/// Structured diagnostic errors for f8 specifications and model validation.
#[derive(Debug, Clone, Error, PartialEq)]
pub enum ModelError {
    #[error(
        "Table '{table}': {context} specifies decimals ({decimals}) for preset '{preset}' which does not support decimals"
    )]
    InvalidPrecisionForPreset {
        table: TableId,
        context: String,
        preset: FormatPreset,
        decimals: u32,
    },

    #[error(
        "Table '{table}': {context} specifies currency ('{currency}') for non-currency preset '{preset}'"
    )]
    InvalidCurrencyForPreset {
        table: TableId,
        context: String,
        preset: FormatPreset,
        currency: CurrencyCode,
    },

    #[error("Table '{table}': subtitle must not be empty or whitespace")]
    EmptyTableSubtitle { table: TableId },

    #[error("Table '{table}': column '{column}' group must not be empty or whitespace")]
    EmptyColumnGroup { table: TableId, column: ColId },

    #[error(
        "Table '{table}': {context} specifies decimals ({decimals}) exceeding maximum supported precision ({max})"
    )]
    PrecisionOutOfBounds {
        table: TableId,
        context: String,
        decimals: u32,
        max: u32,
    },

    #[error("Table '{table}': row '{row}' specifies unknown column '{column}' in cells")]
    UnknownCellColumn {
        table: TableId,
        row: RowId,
        column: ColId,
    },

    #[error(
        "Table '{table}': row '{row}', column '{column}' cell override cannot specify both 'value' and 'expr'"
    )]
    MutuallyExclusiveCellPayload {
        table: TableId,
        row: RowId,
        column: ColId,
    },

    #[error(
        "Table '{table}': row '{row}', column '{column}' detailed cell override specifies neither 'value' nor 'expr'"
    )]
    EmptyCellPayload {
        table: TableId,
        row: RowId,
        column: ColId,
    },

    #[error(
        "Table '{table}': cell at row '{row}', column '{column}' specifies indent ({indent}), but column is a measure axis"
    )]
    InvalidIndentOnMeasureCell {
        table: TableId,
        row: RowId,
        column: ColId,
        indent: u8,
    },

    #[error("Table '{table}': row id must not be empty or whitespace")]
    EmptyRowId { table: TableId },

    #[error("Table '{table}': column id must not be empty or whitespace")]
    EmptyColumnId { table: TableId },

    #[error("Table '{table}': duplicate row id '{row}'")]
    DuplicateRowId { table: TableId, row: RowId },

    #[error("Table '{table}': duplicate column id '{column}'")]
    DuplicateColumnId { table: TableId, column: ColId },

    #[error("Table '{table}': duplicate table id '{table}' across project")]
    DuplicateTableId { table: TableId },

    #[error("Table '{table}' has no data columns declared")]
    EmptyColumns { table: TableId },

    #[error("Table '{table}' has no data rows declared")]
    EmptyRows { table: TableId },

    #[error(
        "Table '{table}': {context} length ({utf16_len} UTF-16 code units) exceeds Excel's maximum ({max})"
    )]
    StringTooLong {
        table: TableId,
        context: String,
        utf16_len: usize,
        max: usize,
    },

    #[error("Project manifest must declare at least one worksheet")]
    EmptySheets,

    #[error("Duplicate sheet name '{sheet}' in project manifest")]
    DuplicateSheetName { sheet: String },

    #[error("Invalid sheet name '{sheet}': {reason}")]
    InvalidSheetName { sheet: String, reason: &'static str },

    #[error("Sheet '{sheet}': invalid hex color code '{color}' for 'tab_color'")]
    InvalidSheetTabColor { sheet: String, color: String },

    #[error(
        "Sheet '{sheet}': freeze_panes ({row}, {col}) exceeds Excel grid bounds ({max_rows} rows, {max_cols} columns)"
    )]
    InvalidFreezePanes {
        sheet: String,
        row: u32,
        col: u32,
        max_rows: u32,
        max_cols: u32,
    },

    #[error(
        "Sheet '{sheet}': invalid grid col_width ({col_width}); expected finite value in 1.0..=255.0"
    )]
    InvalidSheetColWidth { sheet: String, col_width: f64 },

    #[error("Sheet '{sheet}': band {band_index} must contain at least one lane")]
    EmptyBand { sheet: String, band_index: usize },

    #[error(
        "Sheet '{sheet}': band {band_index}, lane {lane_index} must contain at least one table"
    )]
    EmptyLane {
        sheet: String,
        band_index: usize,
        lane_index: usize,
    },

    #[error(
        "Sheet '{sheet}': band 0 cannot specify 'gap' ({gap}) because no preceding band exists"
    )]
    InvalidFirstBandGap { sheet: String, gap: u32 },

    #[error(
        "Sheet '{sheet}': band {band_index} has a single lane and cannot specify 'lane_gap' ({lane_gap})"
    )]
    InvalidSingleLaneGap {
        sheet: String,
        band_index: usize,
        lane_gap: u32,
    },

    #[error(
        "Sheet '{sheet}': band {band_index}, lane {lane_index} has a single table and cannot specify 'table_gap' ({table_gap})"
    )]
    InvalidSingleTableGap {
        sheet: String,
        band_index: usize,
        lane_index: usize,
        table_gap: u32,
    },

    #[error(
        "Table '{table}' is assigned more than once across manifest sheets ('{first_sheet}' and '{second_sheet}')"
    )]
    DuplicateSheetTable {
        table: TableId,
        first_sheet: String,
        second_sheet: String,
    },

    #[error(
        "Sheet '{sheet}': band {band_index}, lane {lane_index} table '{table}' cannot enable 'collapsible' inside a multi-lane band"
    )]
    CollapsibleTableInMultiLaneBand {
        sheet: String,
        band_index: usize,
        lane_index: usize,
        table: TableId,
    },

    #[error(
        "Table '{table}': table id must be a valid f8 identifier ([A-Za-z0-9_]+ with at least one letter or '_', excluding 'TRUE', 'FALSE', '_', and scientific notation)"
    )]
    InvalidTableId { table: TableId },

    #[error(
        "Table '{table}': row '{row}', column '{column}' cell specifies non-finite numeric value ({value})"
    )]
    NonFiniteCellNumber {
        table: TableId,
        row: RowId,
        column: ColId,
        value: f64,
    },

    #[error("Theme '{name}' not found in built-in catalog")]
    ThemeNotFound { name: String },

    #[error("Invalid hex color code '{color}' in theme for field '{field}'")]
    InvalidThemeColor { field: String, color: String },

    #[error(
        "Invalid theme metric '{metric}': expected finite value in {min}..={max}, found {value}"
    )]
    InvalidThemeMetric {
        metric: String,
        value: f64,
        min: f64,
        max: f64,
    },

    #[error("Invalid theme font_family '{font_family}': {reason}")]
    InvalidThemeFontFamily {
        font_family: String,
        reason: &'static str,
    },

    #[error(
        "Invalid theme column width bounds: max_col_width ({max_col_width}) must be greater than or equal to min_col_width ({min_col_width})"
    )]
    InvalidColWidthBounds {
        min_col_width: f64,
        max_col_width: f64,
    },

    #[error("Theme format template for '{preset}' must contain '{{dec}}' placeholder")]
    MissingDecimalPlaceholder { preset: FormatPreset },

    #[error("Theme format template for 'currency' must contain '{{sym}}' placeholder")]
    MissingCurrencySymbolPlaceholder,

    #[error("Decimal precision ({decimals}) exceeds maximum supported precision ({max})")]
    DecimalPrecisionOutOfBounds { decimals: u32, max: u32 },

    #[error(
        "Theme format for '{preset}' specifies precision ({decimals}) exceeding maximum supported precision ({max})"
    )]
    ThemePrecisionOutOfBounds {
        preset: FormatPreset,
        decimals: u32,
        max: u32,
    },

    #[error(
        "Sheet '{sheet}': band 0 cannot specify 'page_break_before' because no preceding band exists"
    )]
    InvalidFirstBandPageBreak { sheet: String },

    #[error(
        "Sheet '{sheet}': band {band_index} specifies 'page_break_before', which requires worksheet 'print' settings"
    )]
    PageBreakWithoutPrint { sheet: String, band_index: usize },

    #[error(
        "Sheet '{sheet}': band {band_index} cannot specify 'page_break_before' when print fit mode is 'fit_page'"
    )]
    PageBreakWithFitPage { sheet: String, band_index: usize },

    #[error("Sheet '{sheet}': {count} manual page breaks exceed Excel's maximum ({max})")]
    TooManyPageBreaks {
        sheet: String,
        count: usize,
        max: usize,
    },

    #[error(
        "Sheet '{sheet}': print {section} must specify at least one of 'left', 'center', or 'right'"
    )]
    EmptyPrintHeaderFooter {
        sheet: String,
        section: HeaderFooterSection,
    },

    #[error("Sheet '{sheet}': invalid print {section} '{zone}' zone: {reason}")]
    InvalidPrintHeaderFooterZone {
        sheet: String,
        section: HeaderFooterSection,
        zone: HeaderFooterZone,
        reason: String,
    },

    #[error(
        "Sheet '{sheet}': invalid theme font_family '{font_family}' for print header/footer: {reason}"
    )]
    InvalidPrintThemeFont {
        sheet: String,
        font_family: String,
        reason: &'static str,
    },

    #[error(
        "Sheet '{sheet}': compiled print {section} length ({utf16_len} UTF-16 code units) exceeds Excel's maximum ({max})"
    )]
    PrintHeaderFooterTooLong {
        sheet: String,
        section: HeaderFooterSection,
        utf16_len: usize,
        max: usize,
    },

    #[error("Table '{table}': conditional format rule #{rule_index} must specify at least one row")]
    EmptyConditionalFormatRows { table: TableId, rule_index: usize },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} must specify at least one column"
    )]
    EmptyConditionalFormatCols { table: TableId, rule_index: usize },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} references unknown row '{row}'"
    )]
    UnknownConditionalFormatRow {
        table: TableId,
        rule_index: usize,
        row: RowId,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} references unknown column '{column}'"
    )]
    UnknownConditionalFormatCol {
        table: TableId,
        rule_index: usize,
        column: ColId,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} specifies duplicate row '{row}'"
    )]
    DuplicateConditionalFormatRow {
        table: TableId,
        rule_index: usize,
        row: RowId,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} specifies duplicate column '{column}'"
    )]
    DuplicateConditionalFormatCol {
        table: TableId,
        rule_index: usize,
        column: ColId,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} targets descriptor column '{column}', but conditional formatting requires measure columns"
    )]
    ConditionalFormatDescriptorColumn {
        table: TableId,
        rule_index: usize,
        column: ColId,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} uses ordering operator '{op}' with a text threshold; text comparisons support only 'equal' and 'not_equal'"
    )]
    InvalidTextComparisonOp {
        table: TableId,
        rule_index: usize,
        op: CellComparisonOp,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} specifies non-finite numeric value ({value}) for '{field}'"
    )]
    NonFiniteConditionalFormatNumber {
        table: TableId,
        rule_index: usize,
        field: &'static str,
        value: f64,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} specifies invalid percentile ({value}) for '{slot}'; expected finite value in 0.0..=100.0"
    )]
    InvalidScalePercentile {
        table: TableId,
        rule_index: usize,
        slot: ScaleAnchorSlot,
        value: f64,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} text threshold length ({utf16_len} UTF-16 code units) exceeds Excel's maximum ({max})"
    )]
    ConditionalFormatTextTooLong {
        table: TableId,
        rule_index: usize,
        utf16_len: usize,
        max: usize,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} uses invalid scale anchor '{anchor_kind}' on '{slot}'"
    )]
    InvalidScaleAnchorSlot {
        table: TableId,
        rule_index: usize,
        slot: ScaleAnchorSlot,
        anchor_kind: &'static str,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} has inverted scale bounds: '{lower_slot}' ({lower_value}) exceeds '{upper_slot}' ({upper_value})"
    )]
    InvertedScaleBounds {
        table: TableId,
        rule_index: usize,
        lower_slot: ScaleAnchorSlot,
        lower_value: f64,
        upper_slot: ScaleAnchorSlot,
        upper_value: f64,
    },

    #[error(
        "Table '{table}': conditional format rule #{rule_index} is completely shadowed by earlier rule(s) {}",
        format_rule_indices(shadowed_by)
    )]
    ShadowedConditionalFormatRule {
        table: TableId,
        rule_index: usize,
        shadowed_by: Vec<usize>,
    },
}

fn format_rule_indices(indices: &[usize]) -> String {
    indices
        .iter()
        .map(|idx| format!("#{idx}"))
        .collect::<Vec<_>>()
        .join(", ")
}
