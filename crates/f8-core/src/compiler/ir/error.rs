use thiserror::Error;

use super::id::CellId;
use crate::model::error::ModelError;
use crate::model::format::{CurrencyCode, FormatPreset, Shade};
use crate::model::id::{ColId, RowId, SheetId, TableId};

/// Errors encountered during intermediate representation construction and symbol registration.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum IrError {
    #[error("duplicate cell definition: '{id}'")]
    DuplicateCell { id: CellId },

    #[error(
        "table '{table}' is already registered on sheet '{first_sheet}', cannot register on sheet '{second_sheet}'"
    )]
    DuplicateTable {
        table: TableId,
        first_sheet: SheetId,
        second_sheet: SheetId,
    },

    #[error("unknown table '{table}' in {context}")]
    UnknownTable { table: TableId, context: String },

    #[error("table '{table}' contains no data columns or rows")]
    EmptyTable { table: TableId },

    #[error(
        "formula parse error in table '{table}'{}: {source}",
        format_parse_coords(row, column)
    )]
    FormulaParse {
        table: TableId,
        row: Option<RowId>,
        column: Option<ColId>,
        source: crate::expr::error::ParseError,
    },

    #[error(
        "Table '{table}': ambiguous expression conflict at row '{row}', col '{column}' (both row and column define vector expressions without a cell override)"
    )]
    AmbiguousExpressionConflict {
        table: TableId,
        row: RowId,
        column: ColId,
    },

    #[error("Table '{table}': unassigned cell at row '{row}', col '{column}'")]
    UnassignedCell {
        table: TableId,
        row: RowId,
        column: ColId,
    },

    #[error(
        "Table '{table}': format conflict at row '{row}' ({row_format}) and column '{column}' ({col_format}) (hint: remove 'format' from either row or column, or specify an explicit cell override)"
    )]
    FormatConflict {
        table: TableId,
        row: RowId,
        column: ColId,
        row_format: FormatPreset,
        col_format: FormatPreset,
    },

    #[error(
        "Table '{table}': decimals conflict at row '{row}' ({row_decimals}) and column '{column}' ({col_decimals}) (hint: remove 'decimals' from either row or column, or specify an explicit cell override)"
    )]
    DecimalsConflict {
        table: TableId,
        row: RowId,
        column: ColId,
        row_decimals: u32,
        col_decimals: u32,
    },

    #[error(
        "Table '{table}': currency conflict at row '{row}' ('{row_currency}') and column '{column}' ('{col_currency}') (hint: remove 'currency' from either row or column, or specify an explicit cell override)"
    )]
    CurrencyConflict {
        table: TableId,
        row: RowId,
        column: ColId,
        row_currency: CurrencyCode,
        col_currency: CurrencyCode,
    },

    #[error(
        "Table '{table}': row '{row}', column '{column}' cell specifies currency ('{currency}') without a resolved 'currency' format preset (hint: set format 'currency' on the cell or column, or on the row for measure columns)"
    )]
    CurrencyRequiresCurrencyFormat {
        table: TableId,
        row: RowId,
        column: ColId,
        currency: CurrencyCode,
    },

    #[error(
        "Table '{table}': shade conflict at row '{row}' ({row_shade}) and column '{column}' ({col_shade}) (hint: remove 'shade' from either row or column, or specify an explicit cell override)"
    )]
    ShadeConflict {
        table: TableId,
        row: RowId,
        column: ColId,
        row_shade: Shade,
        col_shade: Shade,
    },

    #[error("specification validation error: {0}")]
    Model(#[from] ModelError),
}

fn format_parse_coords(row: &Option<RowId>, column: &Option<ColId>) -> String {
    match (row, column) {
        (Some(r), Some(c)) => format!(", row '{r}', col '{c}'"),
        (Some(r), None) => format!(", row '{r}'"),
        (None, Some(c)) => format!(", col '{c}'"),
        (None, None) => String::new(),
    }
}
