//! Pass 4: In-memory topological evaluator and evaluated matrix.
//!
//! Executes formula expressions with Excel parity and topological execution
//! over the cell dependency DAG.

mod context;
pub mod error;
pub mod expr;
pub mod model;

pub use error::EvalError;
pub use expr::eval_expr;
pub(crate) use expr::{ValueLookup, eval_root_expr_validated};
pub use model::EvaluatedModel;

use indexmap::IndexMap;

use crate::compiler::graph::{DependencyGraph, resolve_table_ref};
use crate::compiler::ir::cell::{CellGrid, CellPayload};
use crate::compiler::ir::id::CellId;
use crate::compiler::ir::symbol::SymbolTable;
use crate::functions::{FunctionRegistry, StageAError, StaticRef};
use crate::model::conditional_format::{ConditionalFormatRule, ThresholdValue};
use crate::model::id::TableId;
use crate::model::manifest::ProjectManifest;
use crate::model::table::{TableSpec, ValueLiteral};
use crate::value::{CellValue, ValueType};

/// Statically validates a single cell payload against upstream synthesized types resolved via `lookup_type`.
pub(crate) fn validate_cell_payload<F>(
    cell_id: &CellId,
    payload: &CellPayload,
    symbol_table: &SymbolTable,
    registry: &FunctionRegistry,
    lookup_type: F,
) -> Result<Option<ValueType>, EvalError>
where
    F: Fn(&CellId) -> Option<ValueType>,
{
    match payload {
        CellPayload::Literal(lit) => Ok(CellValue::from(lit).value_type()),
        CellPayload::Formula(expr) => registry
            .validate_and_synth_expr(expr, |table_ref| {
                let slice = resolve_table_ref(cell_id, table_ref, symbol_table)?;
                let elem_types = slice.cells.iter().map(&lookup_type).collect();
                let cells = slice
                    .cells
                    .into_iter()
                    .map(|cid| (cid.table, cid.row, cid.col))
                    .collect();
                Ok(Some(StaticRef {
                    rows: slice.rows,
                    cols: slice.cols,
                    axis_role: slice.axis_role,
                    elem_types,
                    cells,
                }))
            })
            .map_err(|err| match err {
                StageAError::Function(source) => EvalError::function(cell_id.clone(), source),
                StageAError::Resolve(source) => EvalError::Resolve(source),
            }),
    }
}

/// In-memory topological evaluator executing cells across compiled model DAGs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Evaluator;

impl Evaluator {
    /// Statically validates all formula cells across the cell grid in topological dependency order,
    /// threading synthesized `Option<ValueType>` across cells.
    ///
    /// # Errors
    /// Returns [`EvalError`] on the first cell containing an unknown function, signature violation,
    /// static value-type or descriptor-role violation, branch return-type mismatch, scalar slice violation,
    /// or slice rank/dimension error.
    pub fn validate_grid(
        grid: &CellGrid,
        graph: &DependencyGraph,
        symbol_table: &SymbolTable,
        registry: &FunctionRegistry,
    ) -> Result<IndexMap<CellId, Option<ValueType>>, EvalError> {
        let mut cell_types: IndexMap<CellId, Option<ValueType>> =
            IndexMap::with_capacity(graph.node_count());

        for cell_id in graph.topological_order() {
            let cell_node = grid
                .get(cell_id)
                .ok_or_else(|| EvalError::cell_not_found(cell_id.clone()))?;

            let synth_vt = validate_cell_payload(
                cell_id,
                &cell_node.payload,
                symbol_table,
                registry,
                |cid| cell_types.get(cid).copied().flatten(),
            )?;

            cell_types.insert(cell_id.clone(), synth_vt);
        }
        Ok(cell_types)
    }

    /// Evaluates all cells in the grid in topological dependency order.
    ///
    /// - `CellPayload::Literal`: converts directly via `CellValue::from` (`ValueLiteral::Null` remains `CellValue::Empty`).
    /// - `CellPayload::Formula`: evaluates via `eval_root_expr_validated`, rejecting a top-level
    ///   `CellValue::Empty` result with `TypeError::EmptyFormulaResult`.
    ///
    /// # Errors
    /// Returns `EvalError` if static validation fails, a referenced dependency is missing from the grid,
    /// reference resolution fails, or a formula expression encounters a type or compiler-level evaluation error.
    pub fn evaluate(
        grid: &CellGrid,
        graph: &DependencyGraph,
        symbol_table: &SymbolTable,
        registry: &FunctionRegistry,
    ) -> Result<EvaluatedModel, EvalError> {
        let cell_types = Self::validate_grid(grid, graph, symbol_table, registry)?;

        let mut values = IndexMap::with_capacity(graph.node_count());

        for cell_id in graph.topological_order() {
            let cell_node = grid
                .get(cell_id)
                .ok_or_else(|| EvalError::cell_not_found(cell_id.clone()))?;

            let value = match &cell_node.payload {
                CellPayload::Literal(lit) => CellValue::from(lit),
                CellPayload::Formula(expr) => expr::eval_root_expr_validated(
                    expr,
                    cell_id,
                    ValueLookup::Full(&values),
                    symbol_table,
                    registry,
                )?,
            };

            values.insert(cell_id.clone(), value);
        }

        Ok(EvaluatedModel::new(
            values,
            cell_types,
            symbol_table.clone(),
        ))
    }
}

/// Statically validates all declared conditional formatting rules across the workbook in canonical
/// `sheet -> band -> lane -> table` order against Pass 4a synthesized cell types and `CellGrid` payloads.
///
/// - `CellCompare`: rejects explicit `ValueLiteral::Null` target cells and requires every statically
///   typed target cell (`Some(vt)`) to match the threshold's value type (`Number` or `Text`), while
///   permitting standalone error-typed formulas such as `NA()` whose static type is `None`.
/// - `TwoColorScale` / `ThreeColorScale`: requires every statically typed target cell (`Some(vt)`)
///   to have `ValueType::Number`, permitting explicit `ValueLiteral::Null` and error-typed cells.
///
/// # Errors
/// Returns [`EvalError`] on missing table/cell entries, `ValueLiteral::Null` targets on `CellCompare`,
/// or static value-type mismatches between rule targets and thresholds/scales.
pub fn validate_conditional_formats(
    manifest: &ProjectManifest,
    tables: &[TableSpec],
    grid: &CellGrid,
    cell_types: &IndexMap<CellId, Option<ValueType>>,
) -> Result<(), EvalError> {
    let table_map: IndexMap<&TableId, &TableSpec> =
        tables.iter().map(|table| (&table.id, table)).collect();

    for sheet in &manifest.sheets {
        for table_id in sheet.table_ids() {
            let table = table_map
                .get(table_id)
                .copied()
                .ok_or_else(|| EvalError::table_not_found(table_id.clone()))?;

            for (rule_index, cf) in table.conditional_formats.iter().enumerate() {
                match &cf.rule {
                    ConditionalFormatRule::CellCompare {
                        op: _,
                        value,
                        style: _,
                        stop_if_true: _,
                    } => {
                        let expected = match value {
                            ThresholdValue::Number { .. } => ValueType::Number,
                            ThresholdValue::Text { .. } => ValueType::Text,
                        };

                        for row_id in &cf.rows {
                            for col_id in &cf.cols {
                                let cell_id =
                                    CellId::new(table.id.clone(), row_id.clone(), col_id.clone());
                                let cell_node = grid
                                    .get(&cell_id)
                                    .ok_or_else(|| EvalError::cell_not_found(cell_id.clone()))?;
                                if matches!(
                                    cell_node.payload,
                                    CellPayload::Literal(ValueLiteral::Null)
                                ) {
                                    return Err(EvalError::ConditionalFormatNullTarget {
                                        table: table.id.clone(),
                                        rule_index,
                                        cell: Box::new(cell_id),
                                    });
                                }

                                let opt_vt = cell_types
                                    .get(&cell_id)
                                    .copied()
                                    .ok_or_else(|| EvalError::cell_not_found(cell_id.clone()))?;
                                if let Some(actual) = opt_vt
                                    && actual != expected
                                {
                                    return Err(EvalError::ConditionalFormatTypeMismatch {
                                        table: table.id.clone(),
                                        rule_index,
                                        cell: Box::new(cell_id),
                                        expected,
                                        actual,
                                    });
                                }
                            }
                        }
                    }
                    ConditionalFormatRule::TwoColorScale { .. }
                    | ConditionalFormatRule::ThreeColorScale { .. } => {
                        for row_id in &cf.rows {
                            for col_id in &cf.cols {
                                let cell_id =
                                    CellId::new(table.id.clone(), row_id.clone(), col_id.clone());
                                if !grid.contains(&cell_id) {
                                    return Err(EvalError::cell_not_found(cell_id));
                                }
                                let opt_vt = cell_types
                                    .get(&cell_id)
                                    .copied()
                                    .ok_or_else(|| EvalError::cell_not_found(cell_id.clone()))?;
                                if let Some(actual) = opt_vt
                                    && actual != ValueType::Number
                                {
                                    return Err(EvalError::ConditionalFormatTypeMismatch {
                                        table: table.id.clone(),
                                        rule_index,
                                        cell: Box::new(cell_id),
                                        expected: ValueType::Number,
                                        actual,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(())
}
