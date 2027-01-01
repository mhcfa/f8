//! Value-only incremental recomputation over a compiled model DAG.

use std::collections::HashSet;
use std::sync::Arc;

use indexmap::IndexMap;
use petgraph::graph::NodeIndex;

use crate::compiler::error::CompilerError;
use crate::compiler::eval::{
    EvalError, ValueLookup, eval_root_expr_validated, validate_cell_payload,
};
use crate::compiler::ir::cell::CellPayload;
use crate::compiler::ir::id::CellId;
use crate::functions::registry::FunctionRegistry;
use crate::model::MAX_EXCEL_CELL_STRING_UTF16;
use crate::model::error::ModelError;
use crate::model::id::{ColId, RowId, TableId};
use crate::model::table::ValueLiteral;
use crate::value::{CellValue, ValueType};

use super::diagnostics::{self, CheckOptions, CheckReport, Diagnostic, DiagnosticFilter};
use super::error::InspectionError;
use super::model::CellError;
use super::{CompiledModel, snapshot_registry};

/// Immutable, value-only recomputed view sharing a base [`CompiledModel`] and storing only
/// incremental value/type deltas, pinned node barriers, and its active function registry snapshot.
#[derive(Debug, Clone)]
pub struct RecomputedModel {
    base: Arc<CompiledModel>,
    pinned: HashSet<NodeIndex>,
    values: IndexMap<CellId, CellValue>,
    cell_types: IndexMap<CellId, Option<ValueType>>,
    custom_registry: Option<Arc<FunctionRegistry>>,
}

impl CompiledModel {
    /// Incrementally recomputes affected downstream cells after pinning `overrides` using the
    /// function registry retained from compilation (the standard Excel registry by default).
    ///
    /// # Errors
    /// Returns [`CompilerError::Inspection`] if an override coordinate does not exist,
    /// [`CompilerError::Model`] if a numeric override is non-finite or a string override exceeds
    /// `32,767` UTF-16 code units (`ModelError::StringTooLong`), or [`CompilerError::Eval`]
    /// if incremental Stage A static validation or Stage B runtime evaluation fails.
    pub fn recompute(
        self: &Arc<Self>,
        overrides: &IndexMap<CellId, ValueLiteral>,
    ) -> Result<RecomputedModel, CompilerError> {
        self.recompute_with_registry(overrides, self.registry())
    }

    /// Incrementally recomputes affected downstream cells after pinning `overrides` using a custom
    /// [`FunctionRegistry`], persisting that registry snapshot on the returned [`RecomputedModel`].
    ///
    /// # Errors
    /// Returns [`CompilerError::Inspection`] if an override coordinate does not exist,
    /// [`CompilerError::Model`] if a numeric override is non-finite or a string override exceeds
    /// `32,767` UTF-16 code units (`ModelError::StringTooLong`), or [`CompilerError::Eval`]
    /// if incremental Stage A static validation or Stage B runtime evaluation fails.
    pub fn recompute_with_registry(
        self: &Arc<Self>,
        overrides: &IndexMap<CellId, ValueLiteral>,
        registry: &FunctionRegistry,
    ) -> Result<RecomputedModel, CompilerError> {
        recompute_from(
            Arc::clone(self),
            None,
            None,
            None,
            overrides,
            registry,
            self.custom_registry.as_ref(),
        )
    }
}

impl RecomputedModel {
    pub(crate) fn registry(&self) -> &FunctionRegistry {
        match self.custom_registry.as_deref() {
            Some(reg) => reg,
            None => FunctionRegistry::standard_ref(),
        }
    }

    /// Chains another incremental recompute on top of this recomputed view using the function
    /// registry retained by this view, preserving all prior pins unless overwritten in `overrides`.
    ///
    /// # Errors
    /// Returns [`CompilerError::Inspection`] if an override coordinate does not exist,
    /// [`CompilerError::Model`] if a numeric override is non-finite or a string override exceeds
    /// `32,767` UTF-16 code units (`ModelError::StringTooLong`), or [`CompilerError::Eval`]
    /// if incremental Stage A static validation or Stage B runtime evaluation fails.
    pub fn recompute(
        &self,
        overrides: &IndexMap<CellId, ValueLiteral>,
    ) -> Result<Self, CompilerError> {
        self.recompute_with_registry(overrides, self.registry())
    }

    /// Chains another incremental recompute on top of this recomputed view using a custom
    /// [`FunctionRegistry`], persisting that registry snapshot on the returned [`RecomputedModel`]
    /// and preserving all prior pins unless overwritten in `overrides`.
    ///
    /// # Errors
    /// Returns [`CompilerError::Inspection`] if an override coordinate does not exist,
    /// [`CompilerError::Model`] if a numeric override is non-finite or a string override exceeds
    /// `32,767` UTF-16 code units (`ModelError::StringTooLong`), or [`CompilerError::Eval`]
    /// if incremental Stage A static validation or Stage B runtime evaluation fails.
    pub fn recompute_with_registry(
        &self,
        overrides: &IndexMap<CellId, ValueLiteral>,
        registry: &FunctionRegistry,
    ) -> Result<Self, CompilerError> {
        recompute_from(
            Arc::clone(&self.base),
            Some(&self.pinned),
            Some(&self.values),
            Some(&self.cell_types),
            overrides,
            registry,
            self.custom_registry.as_ref(),
        )
    }

    /// Returns the recomputed runtime value for an individual cell.
    ///
    /// # Errors
    /// Returns [`InspectionError::CellNotFound`] if the cell coordinate does not exist.
    pub fn cell_value(
        &self,
        table: &TableId,
        row: &RowId,
        col: &ColId,
    ) -> Result<CellValue, InspectionError> {
        self.base
            .cell_value_with(table, row, col, self.value_lookup())
    }

    /// Returns the formatted display string for an individual cell using base cell formatting.
    ///
    /// # Errors
    /// Returns [`InspectionError::CellNotFound`] if the cell coordinate does not exist.
    pub fn cell_formatted(
        &self,
        table: &TableId,
        row: &RowId,
        col: &ColId,
    ) -> Result<String, InspectionError> {
        self.cell_formatted_with_unit(table, row, col, None)
    }

    /// Returns the formatted display string for an individual cell with an optional numeric unit suffix.
    ///
    /// # Errors
    /// Returns [`InspectionError::CellNotFound`] if the cell coordinate does not exist.
    pub fn cell_formatted_with_unit(
        &self,
        table: &TableId,
        row: &RowId,
        col: &ColId,
        unit: Option<&str>,
    ) -> Result<String, InspectionError> {
        self.base
            .cell_formatted_with(table, row, col, unit, self.value_lookup())
    }

    /// Runs a bounded health-check triage combining immutable base layout/AST diagnostics with
    /// overlay runtime error and value-format diagnostics.
    ///
    /// # Errors
    /// Returns [`InspectionError::TableNotFound`] if any table in `options.input_tables` does not exist.
    pub fn check(&self, options: &CheckOptions) -> Result<CheckReport, InspectionError> {
        diagnostics::check_with(&self.base, self.value_lookup(), self.registry(), options)
    }

    /// Queries structured diagnostic records combining immutable base layout/AST diagnostics with
    /// overlay runtime error and value-format diagnostics.
    ///
    /// # Errors
    /// Returns [`InspectionError::SheetNotFound`] if any sheet in `filter.sheets` does not exist,
    /// or [`InspectionError::TableNotFound`] if any table in `filter.tables` or `filter.input_tables`
    /// does not exist.
    pub fn diagnostics(
        &self,
        filter: &DiagnosticFilter,
    ) -> Result<Vec<Diagnostic>, InspectionError> {
        diagnostics::diagnostics_with(&self.base, self.value_lookup(), self.registry(), filter)
    }

    /// Fast-path check returning `true` iff any error-severity runtime error exists in the recomputed view.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        diagnostics::has_errors_with(&self.base, self.value_lookup(), self.registry())
    }

    /// Returns all active runtime Excel domain errors sorted roots-first (`Error`-severity roots
    /// before unpropagated `NA()` roots, then propagated cascades), breaking ties by canonical
    /// `sheet -> band -> lane -> table -> row -> column` position.
    #[must_use]
    pub fn errors(&self) -> Vec<CellError> {
        diagnostics::errors_with(&self.base, self.value_lookup(), self.registry())
    }

    /// Resolves coordinate arguments from either 3 positional tokens or 1 canonical IR string into a [`CellId`].
    ///
    /// # Errors
    /// Returns [`InspectionError::InvalidCoordinate`] if the arguments do not form a valid coordinate.
    pub fn parse_coordinate(
        &self,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
    ) -> Result<CellId, InspectionError> {
        self.base.parse_coordinate(target, row, col)
    }

    fn value_lookup(&self) -> ValueLookup<'_> {
        ValueLookup::Overlay {
            base: self.base.evaluated.values(),
            overlay: &self.values,
        }
    }
}

fn lookup_active_value<'a>(
    base: &'a CompiledModel,
    overlay: Option<&'a IndexMap<CellId, CellValue>>,
    id: &CellId,
) -> &'a CellValue {
    overlay
        .and_then(|map| map.get(id))
        .or_else(|| base.evaluated.get_cell(id))
        .unwrap_or(&CellValue::Empty)
}

fn lookup_active_type(
    base: &CompiledModel,
    overlay: Option<&IndexMap<CellId, Option<ValueType>>>,
    id: &CellId,
) -> Option<ValueType> {
    if let Some(map) = overlay
        && let Some(&vt) = map.get(id)
    {
        return vt;
    }
    base.evaluated.get_cell_type(id)
}

fn cell_values_identical(a: &CellValue, b: &CellValue) -> bool {
    if let (CellValue::Number(x), CellValue::Number(y)) = (a, b) {
        return x.to_bits() == y.to_bits();
    }
    a == b
}

fn recompute_from(
    base: Arc<CompiledModel>,
    prev_pinned: Option<&HashSet<NodeIndex>>,
    prev_values: Option<&IndexMap<CellId, CellValue>>,
    prev_cell_types: Option<&IndexMap<CellId, Option<ValueType>>>,
    overrides: &IndexMap<CellId, ValueLiteral>,
    registry: &FunctionRegistry,
    reusable_registry: Option<&Arc<FunctionRegistry>>,
) -> Result<RecomputedModel, CompilerError> {
    let mut next_pinned = prev_pinned.cloned().unwrap_or_default();
    let mut next_values = prev_values.cloned().unwrap_or_default();
    let mut next_cell_types = prev_cell_types.cloned().unwrap_or_default();

    let mut changed_seeds: Vec<NodeIndex> = Vec::with_capacity(overrides.len());
    let mut needs_stage_a = false;

    for (cell_id, literal) in overrides {
        let Some(node_idx) = base.graph.node_index(cell_id) else {
            return Err(CompilerError::Inspection(InspectionError::CellNotFound(
                cell_id.clone(),
            )));
        };

        match literal {
            ValueLiteral::Number(n) if !n.is_finite() => {
                return Err(CompilerError::Model(ModelError::NonFiniteCellNumber {
                    table: cell_id.table.clone(),
                    row: cell_id.row.clone(),
                    column: cell_id.col.clone(),
                    value: *n,
                }));
            }
            ValueLiteral::String(s) if s.len() > MAX_EXCEL_CELL_STRING_UTF16 => {
                let utf16_len = s.encode_utf16().count();
                if utf16_len > MAX_EXCEL_CELL_STRING_UTF16 {
                    return Err(CompilerError::Model(ModelError::StringTooLong {
                        table: cell_id.table.clone(),
                        context: format!("row '{}', column '{}' cell", cell_id.row, cell_id.col),
                        utf16_len,
                        max: MAX_EXCEL_CELL_STRING_UTF16,
                    }));
                }
            }
            ValueLiteral::Number(_)
            | ValueLiteral::String(_)
            | ValueLiteral::Boolean(_)
            | ValueLiteral::Null => {}
        }

        let prev_val = lookup_active_value(&base, prev_values, cell_id);
        let prev_type = lookup_active_type(&base, prev_cell_types, cell_id);

        let new_val = CellValue::from(literal);
        let new_type = new_val.value_type();

        let val_changed = !cell_values_identical(prev_val, &new_val);
        let type_changed = prev_type != new_type;

        next_pinned.insert(node_idx);

        if val_changed || type_changed {
            changed_seeds.push(node_idx);
            next_values.insert(cell_id.clone(), new_val);
        }

        if type_changed {
            needs_stage_a = true;
            next_cell_types.insert(cell_id.clone(), new_type);
        }
    }

    if !changed_seeds.is_empty() {
        let dirty_nodes = base.graph.dirty_dependents(&changed_seeds, &next_pinned);

        if needs_stage_a {
            for &node_idx in &dirty_nodes {
                let Some(cell_id) = base.graph.cell_id(node_idx) else {
                    continue;
                };
                let cell_node = base
                    .grid
                    .get(cell_id)
                    .ok_or_else(|| EvalError::cell_not_found(cell_id.clone()))?;

                let synth_vt = validate_cell_payload(
                    cell_id,
                    &cell_node.payload,
                    &base.symbol_table,
                    registry,
                    |cid| lookup_active_type(&base, Some(&next_cell_types), cid),
                )?;

                next_cell_types.insert(cell_id.clone(), synth_vt);
            }
        }

        for &node_idx in &dirty_nodes {
            let Some(cell_id) = base.graph.cell_id(node_idx) else {
                continue;
            };
            let cell_node = base
                .grid
                .get(cell_id)
                .ok_or_else(|| EvalError::cell_not_found(cell_id.clone()))?;

            let value = match &cell_node.payload {
                CellPayload::Literal(lit) => CellValue::from(lit),
                CellPayload::Formula(expr) => eval_root_expr_validated(
                    expr,
                    cell_id,
                    ValueLookup::Overlay {
                        base: base.evaluated.values(),
                        overlay: &next_values,
                    },
                    &base.symbol_table,
                    registry,
                )?,
            };

            next_values.insert(cell_id.clone(), value);
        }
    }

    Ok(RecomputedModel {
        base,
        pinned: next_pinned,
        values: next_values,
        cell_types: next_cell_types,
        custom_registry: snapshot_registry(registry, reusable_registry),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::Compiler;
    use crate::model::manifest::{ProjectManifest, SheetSpec};
    use crate::model::table::{CellInput, ColumnSpec, RowSpec, TableSpec};

    fn minimal_model_specs() -> (ProjectManifest, Vec<TableSpec>) {
        let manifest = ProjectManifest {
            model_name: "RegistrySnapshotUnit".into(),
            theme: Default::default(),
            sheets: vec![SheetSpec {
                name: "S1".into(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands(["T"]),
            }],
        };
        let mut tbl = TableSpec::new("T", "T");
        tbl.columns = vec![ColumnSpec::new("c1")];
        tbl.rows = vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(2.0)),
            RowSpec::new("b").with_expr(r#"T["a", @col] + 1"#),
        ];
        (manifest, vec![tbl])
    }

    #[test]
    fn standard_path_uses_none_and_custom_path_reuses_arc() {
        let (manifest, tables) = minimal_model_specs();

        // Standard compile + chained recompute allocate zero custom_registry Arcs
        let Ok(std_compiled_raw) = Compiler::compile(&manifest, &tables) else {
            panic!("standard compile must succeed");
        };
        let std_compiled = Arc::new(std_compiled_raw);
        assert!(std_compiled.custom_registry.is_none());
        assert!(std::ptr::eq(
            std_compiled.registry(),
            FunctionRegistry::standard_ref()
        ));

        let mut ov = IndexMap::new();
        ov.insert(CellId::new("T", "a", "c1"), ValueLiteral::Number(5.0));
        let Ok(std_r1) = std_compiled.recompute(&ov) else {
            panic!("standard recompute must succeed");
        };
        assert!(std_r1.custom_registry.is_none());
        assert!(std::ptr::eq(
            std_r1.registry(),
            FunctionRegistry::standard_ref()
        ));

        let Ok(std_r2) = std_r1.recompute(&ov) else {
            panic!("chained standard recompute must succeed");
        };
        assert!(std_r2.custom_registry.is_none());

        // Caller-owned registry is snapshotted once and shared by Arc across default recomputes
        let owned_reg = FunctionRegistry::standard();
        let Ok(custom_compiled_raw) =
            Compiler::compile_with_registry(&manifest, &tables, &owned_reg)
        else {
            panic!("custom compile must succeed");
        };
        let custom_compiled = Arc::new(custom_compiled_raw);
        let Some(ref base_arc) = custom_compiled.custom_registry else {
            panic!("caller-owned registry must be snapshotted");
        };

        let Ok(custom_r1) = custom_compiled.recompute(&ov) else {
            panic!("custom recompute must succeed");
        };
        let Some(ref r1_arc) = custom_r1.custom_registry else {
            panic!("custom recompute must retain snapshot");
        };
        assert!(Arc::ptr_eq(base_arc, r1_arc));

        let Ok(custom_r2) = custom_r1.recompute(&ov) else {
            panic!("chained custom recompute must succeed");
        };
        let Some(ref r2_arc) = custom_r2.custom_registry else {
            panic!("chained custom recompute must retain snapshot");
        };
        assert!(Arc::ptr_eq(base_arc, r2_arc));

        // Overriding back to FunctionRegistry::standard_ref() stores None (zero allocation, no base fallback)
        let Ok(back_to_std_from_base) =
            custom_compiled.recompute_with_registry(&ov, FunctionRegistry::standard_ref())
        else {
            panic!("override base to standard_ref must succeed");
        };
        assert!(back_to_std_from_base.custom_registry.is_none());
        assert!(std::ptr::eq(
            back_to_std_from_base.registry(),
            FunctionRegistry::standard_ref()
        ));

        let Ok(back_to_std_from_r1) =
            custom_r1.recompute_with_registry(&ov, FunctionRegistry::standard_ref())
        else {
            panic!("override recomputed view to standard_ref must succeed");
        };
        assert!(back_to_std_from_r1.custom_registry.is_none());
        assert!(std::ptr::eq(
            back_to_std_from_r1.registry(),
            FunctionRegistry::standard_ref()
        ));

        // Empty caller-owned registry is snapshotted rather than normalized to standard_ref()
        let empty = FunctionRegistry::new();
        let snap_empty = snapshot_registry(&empty, None);
        assert!(snap_empty.is_some());
        assert!(snapshot_registry(FunctionRegistry::standard_ref(), Some(base_arc)).is_none());
    }
}
