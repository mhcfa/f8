use super::error::EvalError;
use super::expr::ValueLookup;
use crate::compiler::graph::resolve_table_ref;
use crate::compiler::ir::id::CellId;
use crate::compiler::ir::symbol::SymbolTable;
use crate::expr::ast::{Expr, TableRef};
use crate::functions::error::FunctionError;
use crate::functions::registry::FunctionRegistry;
use crate::functions::traits::{EvalContext, RangeGrid};
use crate::value::CellValue;

/// Concrete evaluation context bridging cell coordinates and evaluated values to function implementations
/// for already-validated formula ASTs.
#[derive(Clone, Copy)]
pub(crate) struct CellEvalContext<'a> {
    /// Origin cell identifier being evaluated.
    pub(crate) origin: &'a CellId,
    /// Pre-evaluated cell value lookup (full map or base + overlay).
    pub(crate) values: ValueLookup<'a>,
    /// Model metadata and symbol definitions.
    pub(crate) symbol_table: &'a SymbolTable,
    /// Registered Excel functions.
    pub(crate) registry: &'a FunctionRegistry,
}

impl<'a> CellEvalContext<'a> {
    /// Constructs a new `CellEvalContext`.
    #[must_use]
    pub(crate) const fn new(
        origin: &'a CellId,
        values: ValueLookup<'a>,
        symbol_table: &'a SymbolTable,
        registry: &'a FunctionRegistry,
    ) -> Self {
        Self {
            origin,
            values,
            symbol_table,
            registry,
        }
    }
}

impl EvalContext for CellEvalContext<'_> {
    fn eval_expr(&self, expr: &Expr) -> Result<CellValue, FunctionError> {
        super::expr::eval_expr_validated(
            expr,
            self.origin,
            self.values,
            self.symbol_table,
            self.registry,
        )
        .map_err(|err| match err {
            EvalError::Function { source, .. } => *source,
            EvalError::Type { source, .. } => FunctionError::Type(source),
            EvalError::SliceInScalarContext { rows, cols, .. } => {
                FunctionError::SliceInScalarContext { rows, cols }
            }
            EvalError::UnevaluatedDependency(cid) => FunctionError::UnevaluatedCell {
                table: cid.table,
                row: cid.row,
                col: cid.col,
            },
            other @ (EvalError::CellNotFound(_)
            | EvalError::Resolve(_)
            | EvalError::TableNotFound(_)
            | EvalError::RowNotFound { .. }
            | EvalError::ConditionalFormatTypeMismatch { .. }
            | EvalError::ConditionalFormatNullTarget { .. }
            | EvalError::EvaluatedStringTooLong { .. }) => FunctionError::EvaluationFailure {
                function: "eval_expr",
                message: other.to_string(),
            },
        })
    }

    fn eval_range(&self, table_ref: &TableRef) -> Result<RangeGrid, FunctionError> {
        let slice =
            resolve_table_ref(self.origin, table_ref, self.symbol_table).map_err(|err| {
                FunctionError::EvaluationFailure {
                    function: "eval_range",
                    message: err.to_string(),
                }
            })?;

        let mut values = Vec::with_capacity(slice.cells.len());
        for cell_id in &slice.cells {
            let val = self.values.get(cell_id).cloned().ok_or_else(|| {
                FunctionError::UnevaluatedCell {
                    table: cell_id.table.clone(),
                    row: cell_id.row.clone(),
                    col: cell_id.col.clone(),
                }
            })?;
            values.push(val);
        }

        Ok(RangeGrid {
            rows: slice.rows,
            cols: slice.cols,
            values,
        })
    }
}
