//! Domain errors occurring during model inspection queries.

use thiserror::Error;

use crate::compiler::ir::id::CellId;
use crate::model::id::{SheetId, TableId};

/// Domain errors occurring during model inspection queries.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum InspectionError {
    /// Referenced table was not found in the compiled model.
    #[error("Table '{0}' not found in compiled model")]
    TableNotFound(TableId),

    /// Referenced cell was not found in the compiled model grid.
    #[error("Cell '{0}' not found in compiled model")]
    CellNotFound(CellId),

    /// Referenced worksheet was not found in the compiled model.
    #[error("Sheet '{0}' not found in compiled model")]
    SheetNotFound(SheetId),

    /// Invalid coordinate arguments format.
    #[error(
        "Invalid coordinate '{0}': expected 3 positional arguments (<table row col>) or 1 canonical IR string (Table[\"row\", \"col\"])"
    )]
    InvalidCoordinate(String),

    /// Invalid option or filter argument supplied to an inspection query.
    #[error("{reason}")]
    InvalidOption {
        /// Human-readable reason explaining the invalid option or constraint violation.
        reason: String,
    },
}
