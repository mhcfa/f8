//! Diagnostic errors occurring during OpenXML emission and format synthesis.

use thiserror::Error;

use crate::compiler::ir::id::CellId;
use crate::compiler::lowering::LoweringError;
use crate::model::error::ModelError;
use crate::model::id::{SheetId, TableId};

/// Diagnostic errors occurring during OpenXML styling, format synthesis, and workbook emission.
#[derive(Debug, Error)]
pub enum EmissionError {
    /// Failure during xlsx generation or format configuration.
    #[error("Excel emission error: {0}")]
    Xlsx(#[source] Box<rust_xlsxwriter::XlsxError>),

    /// Invalid hex color string encountered during theme translation.
    #[error(
        "Invalid hex color for '{field}': '{color}'. Expected format '#RGB', '#RRGGBB', or '#RRGGBBAA'."
    )]
    InvalidColor {
        /// Name of the theme palette field.
        field: String,
        /// Invalid color string value.
        color: String,
    },

    /// Theme or number format resolution error.
    #[error("Theme resolution error: {0}")]
    Model(#[from] ModelError),

    /// Formula lowering error occurring during OpenXML formula emission.
    #[error("Formula lowering error: {0}")]
    Lowering(#[from] LoweringError),

    /// Worksheet declared in manifest was not found in layout.
    #[error("Worksheet '{sheet}' was not found in layout")]
    MissingSheet {
        /// Worksheet identifier.
        sheet: SheetId,
    },

    /// Table placement was not found in layout.
    #[error("Table '{table}' was not found in layout")]
    MissingTable {
        /// Table identifier.
        table: TableId,
    },

    /// Cell coordinate or node was not found in layout or grid.
    #[error("Cell '{cell}' was not found in layout or grid")]
    MissingCell {
        /// Cell identifier.
        cell: CellId,
    },

    /// Lowered formula string for a formula cell was not found.
    #[error("Lowered formula for cell '{cell}' was not found")]
    MissingFormula {
        /// Cell identifier.
        cell: CellId,
    },

    /// Evaluated value for a formula cell was not found.
    #[error("Evaluated value for cell '{cell}' was not found")]
    MissingEvaluatedCell {
        /// Cell identifier.
        cell: CellId,
    },

    /// Strict workbook emission aborted because error-severity runtime errors are present.
    #[error("{}", format_strict_check_failed(*error_count, *root_error_count, sample_roots))]
    StrictCheckFailed {
        /// Total number of error-severity runtime errors.
        error_count: usize,
        /// Number of root error-severity runtime errors.
        root_error_count: usize,
        /// Up to `MAX_CHECK_TARGETS` sample root error coordinates in canonical order.
        sample_roots: Vec<CellId>,
    },
}

fn format_strict_check_failed(
    error_count: usize,
    root_error_count: usize,
    sample_roots: &[CellId],
) -> String {
    let mut msg = format!(
        "Strict emission failed: {error_count} runtime error(s) ({root_error_count} root(s))"
    );
    if !sample_roots.is_empty() {
        let joined: Vec<String> = sample_roots.iter().map(ToString::to_string).collect();
        msg.push_str("; sample roots: ");
        msg.push_str(&joined.join(", "));
        let remaining = root_error_count.saturating_sub(sample_roots.len());
        if remaining > 0 {
            msg.push_str(&format!(" (+{remaining} more)"));
        }
    }
    msg
}

impl From<rust_xlsxwriter::XlsxError> for EmissionError {
    fn from(err: rust_xlsxwriter::XlsxError) -> Self {
        Self::Xlsx(Box::new(err))
    }
}
