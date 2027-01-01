//! Pass 1–6a unified compilation artifact and in-memory inspection facade.

pub mod diagnostics;
pub mod error;
pub(crate) mod layout_metrics;
pub mod markdown;
pub mod model;
pub mod recompute;

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use indexmap::IndexMap;

pub use diagnostics::{
    ActionSyntax, CheckItem, CheckOptions, CheckReport, CheckStatus, Diagnostic, DiagnosticCode,
    DiagnosticFilter, DiagnosticSeverity, FORMULA_COMPLEXITY_MAX_REFS,
    FORMULA_COMPLEXITY_MAX_UTF16, MAX_CHECK_TARGETS, NextAction, RuntimeErrorOrigin,
};
pub use error::InspectionError;
pub use model::{
    CellError, CellInspection, CellNeighborInspection, ColumnInspection, DependencyNode,
    DependencyTraceFormat, DependencyTraceOptions, DependencyTree, DependencyTruncation,
    ModelMarkdownDetail, ModelMarkdownOptions, ModelSummary, RowInspection, SheetCellInspection,
    SheetCellKind, SheetInspection, SheetRowInspection, SheetSummary, TableCellInfo,
    TableInspection, TableSummary,
};
pub use recompute::RecomputedModel;

use crate::compiler::emission::{EmissionError, EmissionOptions, WorkbookEmitter};
use crate::compiler::error::CompilerError;
use crate::compiler::eval::{EvaluatedModel, ValueLookup};
use crate::compiler::graph::DependencyGraph;
use crate::compiler::ir::cell::{CellGrid, CellPayload};
use crate::compiler::ir::id::CellId;
use crate::compiler::ir::symbol::SymbolTable;
use crate::compiler::layout::{
    HeaderCellContent, HeaderTierPosition, LayoutMap, coordinate_to_a1, resolve_header_tiers,
};
use crate::compiler::lowering::LoweredFormulaMap;
use crate::compiler::lowering::address::format_sheet_address;
use crate::functions::registry::FunctionRegistry;
use crate::model::format::{CurrencyCode, FormatPreset, SemanticStyle};
use crate::model::id::{ColId, RowId, SheetId, TableId};
use crate::model::manifest::ProjectManifest;
use crate::model::table::{
    AxisRole, ColumnSpec, RowSpec, TableSpec, ValueLiteral, is_valid_table_id,
};
use crate::model::theme::Theme;
use crate::value::format::resolve_effective_decimals;
use crate::value::{CellValue, format_cell_value_with_unit};

/// Unified compiled model consolidating all pass artifacts.
#[derive(Debug, Clone)]
pub struct CompiledModel {
    /// Declarative project manifest.
    pub manifest: ProjectManifest,
    /// Declarative table specifications indexed by table ID.
    pub tables: IndexMap<TableId, TableSpec>,
    /// Resolved visual and typographic theme.
    pub theme: Theme,
    /// Model symbol table.
    pub symbol_table: SymbolTable,
    /// Expanded intermediate representation cell grid.
    pub grid: CellGrid,
    /// Directed dependency graph.
    pub graph: DependencyGraph,
    /// Topologically evaluated in-memory cell values.
    pub evaluated: EvaluatedModel,
    /// Planned 2D spatial layout and physical sheet coordinates.
    pub layout_map: LayoutMap,
    /// Lowered concrete Excel formula strings.
    pub lowered_map: LoweredFormulaMap,
    pub(crate) custom_registry: Option<Arc<FunctionRegistry>>,
}

impl PartialEq for CompiledModel {
    fn eq(&self, other: &Self) -> bool {
        self.manifest == other.manifest
            && self.tables == other.tables
            && self.theme == other.theme
            && self.symbol_table == other.symbol_table
            && self.grid == other.grid
            && self.graph == other.graph
            && self.evaluated == other.evaluated
            && self.layout_map == other.layout_map
            && self.lowered_map == other.lowered_map
    }
}

pub(crate) fn snapshot_registry(
    registry: &FunctionRegistry,
    reusable: Option<&Arc<FunctionRegistry>>,
) -> Option<Arc<FunctionRegistry>> {
    if std::ptr::eq(registry, FunctionRegistry::standard_ref()) {
        return None;
    }
    if let Some(existing) = reusable
        && std::ptr::eq(registry, existing.as_ref())
    {
        return Some(Arc::clone(existing));
    }
    Some(Arc::new(registry.clone()))
}

impl CompiledModel {
    pub(crate) fn registry(&self) -> &FunctionRegistry {
        match self.custom_registry.as_deref() {
            Some(reg) => reg,
            None => FunctionRegistry::standard_ref(),
        }
    }
    /// Directly emits an OpenXML `.xlsx` workbook byte buffer from the compiled model.
    ///
    /// # Errors
    /// Returns [`CompilerError`] if `options.strict` is `true` and error-severity runtime errors
    /// exist ([`EmissionError::StrictCheckFailed`]), or if workbook emission fails.
    pub fn emit_workbook(&self, options: &EmissionOptions) -> Result<Vec<u8>, CompilerError> {
        if options.strict
            && let Some((error_count, root_error_count, sample_roots)) =
                diagnostics::strict_check_failure_summary(self)
        {
            return Err(CompilerError::Emission(EmissionError::StrictCheckFailed {
                error_count,
                root_error_count,
                sample_roots,
            }));
        }

        let tables_vec: Vec<TableSpec> = self.tables.values().cloned().collect();
        let buffer = WorkbookEmitter::emit_to_buffer(
            &self.manifest,
            &tables_vec,
            &self.symbol_table,
            &self.grid,
            &self.layout_map,
            &self.lowered_map,
            &self.theme,
            Some(&self.evaluated),
            options,
        )?;
        Ok(buffer)
    }

    /// Runs a bounded health-check triage across runtime errors, layout/print checks,
    /// AST/value-format checks, and optional unreferenced input checks.
    ///
    /// # Errors
    /// Returns [`InspectionError::TableNotFound`] if any table in `options.input_tables` does not exist.
    pub fn check(&self, options: &CheckOptions) -> Result<CheckReport, InspectionError> {
        diagnostics::check_with(
            self,
            ValueLookup::Full(self.evaluated.values()),
            self.registry(),
            options,
        )
    }

    /// Queries structured diagnostic records across the model with optional filters.
    ///
    /// # Errors
    /// Returns [`InspectionError::SheetNotFound`] if any sheet in `filter.sheets` does not exist,
    /// or [`InspectionError::TableNotFound`] if any table in `filter.tables` or `filter.input_tables`
    /// does not exist.
    pub fn diagnostics(
        &self,
        filter: &DiagnosticFilter,
    ) -> Result<Vec<Diagnostic>, InspectionError> {
        diagnostics::diagnostics_with(
            self,
            ValueLookup::Full(self.evaluated.values()),
            self.registry(),
            filter,
        )
    }

    /// Fast-path check returning `true` iff any error-severity runtime error exists in the model.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        diagnostics::has_errors_with(
            self,
            ValueLookup::Full(self.evaluated.values()),
            self.registry(),
        )
    }

    /// Returns all non-null measure literal cells with zero downstream formula dependents
    /// across the selected sheets/tables in canonical `sheet -> band -> lane -> table -> row -> col` order.
    ///
    /// # Errors
    /// Returns [`InspectionError::SheetNotFound`] if any sheet in `sheets` does not exist, or
    /// [`InspectionError::TableNotFound`] if any table in `tables` does not exist.
    pub fn unreferenced_inputs(
        &self,
        sheets: Option<&[SheetId]>,
        tables: Option<&[TableId]>,
    ) -> Result<Vec<CellId>, InspectionError> {
        diagnostics::unreferenced_inputs(self, sheets, tables)
    }

    /// Returns a high-level summary of the model, sheets, tables, disjoint cell counts, and diagnostic rollups.
    #[must_use]
    pub fn summary(&self) -> ModelSummary {
        let base_diagnostics = diagnostics::collect_base_diagnostics(self);
        self.summary_with_diagnostics(&base_diagnostics)
    }

    pub(super) fn summary_with_diagnostics(
        &self,
        base_diagnostics: &[diagnostics::Diagnostic],
    ) -> ModelSummary {
        let mut sheets = Vec::with_capacity(self.manifest.sheets.len());
        let mut total_tables = 0;
        let mut total_cells = 0;
        let mut total_measure_inputs = 0;
        let mut total_formula_cells = 0;
        let mut total_descriptor_cells = 0;
        let mut total_empty_cells = 0;

        for sheet_spec in &self.manifest.sheets {
            let sheet_id = SheetId::from(sheet_spec.name.as_str());
            let mut sheet_tables = Vec::new();
            let mut sheet_cells = 0;

            for table_id in self.symbol_table.tables_on_sheet(&sheet_id) {
                let Some(table_spec) = self.tables.get(table_id) else {
                    continue;
                };
                let mut cell_count = 0;
                let mut measure_inputs = 0;
                let mut formula_cells = 0;
                let mut descriptor_cells = 0;
                let mut empty_cells = 0;

                for col in &table_spec.columns {
                    let ColumnSpec::Data(col_data) = col else {
                        continue;
                    };
                    for row in &table_spec.rows {
                        let RowSpec::Data(row_data) = row else {
                            continue;
                        };
                        let cell_id = CellId::new(
                            table_spec.id.clone(),
                            row_data.id.clone(),
                            col_data.id.clone(),
                        );
                        if let Some(cell_node) = self.grid.get(&cell_id) {
                            cell_count += 1;
                            match (&cell_node.payload, col_data.role) {
                                (
                                    CellPayload::Formula(_),
                                    AxisRole::Measure | AxisRole::Descriptor,
                                ) => {
                                    formula_cells += 1;
                                }
                                (
                                    CellPayload::Literal(ValueLiteral::Null),
                                    AxisRole::Measure | AxisRole::Descriptor,
                                ) => {
                                    empty_cells += 1;
                                }
                                (
                                    CellPayload::Literal(
                                        ValueLiteral::Number(_)
                                        | ValueLiteral::String(_)
                                        | ValueLiteral::Boolean(_),
                                    ),
                                    AxisRole::Descriptor,
                                ) => {
                                    descriptor_cells += 1;
                                }
                                (
                                    CellPayload::Literal(
                                        ValueLiteral::Number(_)
                                        | ValueLiteral::String(_)
                                        | ValueLiteral::Boolean(_),
                                    ),
                                    AxisRole::Measure,
                                ) => {
                                    measure_inputs += 1;
                                }
                            }
                        }
                    }
                }

                sheet_cells += cell_count;
                total_measure_inputs += measure_inputs;
                total_formula_cells += formula_cells;
                total_descriptor_cells += descriptor_cells;
                total_empty_cells += empty_cells;

                sheet_tables.push(TableSummary {
                    id: table_spec.id.clone(),
                    title: table_spec.title.clone(),
                    row_count: table_spec.rows.len(),
                    col_count: table_spec.columns.len(),
                    cell_count,
                    measure_inputs,
                    formula_cells,
                    descriptor_cells,
                    empty_cells,
                });
            }

            total_tables += sheet_tables.len();
            total_cells += sheet_cells;

            sheets.push(SheetSummary {
                name: sheet_id,
                tables: sheet_tables,
                total_cells: sheet_cells,
            });
        }

        let (error_count, root_error_count, warning_count, diagnostics_by_code) =
            diagnostics::summary_rollups_from_diagnostics(base_diagnostics);

        ModelSummary {
            model_name: self.manifest.model_name.clone(),
            theme_name: self.theme.name.clone(),
            sheets,
            total_sheets: self.manifest.sheets.len(),
            total_tables,
            total_cells,
            total_measure_inputs,
            total_formula_cells,
            total_descriptor_cells,
            total_empty_cells,
            error_count,
            root_error_count,
            warning_count,
            diagnostics_by_code,
        }
    }

    /// Returns all runtime Excel domain errors discovered across the workbook sorted roots-first
    /// (`Error`-severity roots before unpropagated `NA()` roots, then propagated cascades),
    /// breaking ties by canonical `sheet -> band -> lane -> table -> row -> column` position.
    #[must_use]
    pub fn errors(&self) -> Vec<CellError> {
        diagnostics::errors_with(
            self,
            ValueLookup::Full(self.evaluated.values()),
            self.registry(),
        )
    }

    /// Returns the topologically evaluated runtime value for an individual cell.
    ///
    /// # Errors
    /// Returns [`InspectionError::CellNotFound`] if the cell coordinate does not exist.
    pub fn cell_value(
        &self,
        table: &TableId,
        row: &RowId,
        col: &ColId,
    ) -> Result<CellValue, InspectionError> {
        self.cell_value_with(table, row, col, ValueLookup::Full(self.evaluated.values()))
    }

    pub(super) fn cell_value_with(
        &self,
        table: &TableId,
        row: &RowId,
        col: &ColId,
        values: ValueLookup<'_>,
    ) -> Result<CellValue, InspectionError> {
        let cell_id = CellId::new(table.clone(), row.clone(), col.clone());
        if !self.grid.contains(&cell_id) {
            return Err(InspectionError::CellNotFound(cell_id));
        }
        Ok(values.get(&cell_id).cloned().unwrap_or(CellValue::Empty))
    }

    /// Returns the pre-formatted display string for an individual cell.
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

    /// Returns the pre-formatted display string for an individual cell with an optional numeric unit suffix.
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
        self.cell_formatted_with(
            table,
            row,
            col,
            unit,
            ValueLookup::Full(self.evaluated.values()),
        )
    }

    pub(super) fn cell_formatted_with(
        &self,
        table: &TableId,
        row: &RowId,
        col: &ColId,
        unit: Option<&str>,
        values: ValueLookup<'_>,
    ) -> Result<String, InspectionError> {
        let cell_id = CellId::new(table.clone(), row.clone(), col.clone());
        let cell_node = self
            .grid
            .get(&cell_id)
            .ok_or_else(|| InspectionError::CellNotFound(cell_id.clone()))?;
        let evaluated_value = values.get(&cell_id).unwrap_or(&CellValue::Empty);
        Ok(self.format_value_with_unit(
            evaluated_value,
            cell_node.format,
            cell_node.decimals,
            cell_node.currency,
            unit,
        ))
    }

    /// Inspects an individual cell by table, row, and column identifiers.
    ///
    /// # Errors
    /// Returns [`InspectionError::CellNotFound`] if the cell coordinate does not exist.
    pub fn inspect_cell(
        &self,
        table: &TableId,
        row: &RowId,
        col: &ColId,
    ) -> Result<CellInspection, InspectionError> {
        let cell_id = CellId::new(table.clone(), row.clone(), col.clone());
        let cell_node = self
            .grid
            .get(&cell_id)
            .ok_or_else(|| InspectionError::CellNotFound(cell_id.clone()))?;

        let physical_coord = self
            .layout_map
            .get_cell(&cell_id)
            .ok_or_else(|| InspectionError::CellNotFound(cell_id.clone()))?;

        let physical_address = format_sheet_address(&physical_coord.sheet, &physical_coord.a1);
        let evaluated_value = self
            .evaluated
            .get_cell(&cell_id)
            .cloned()
            .unwrap_or(CellValue::Empty);

        let (is_formula, formula_expr) = match &cell_node.payload {
            CellPayload::Formula(expr) => (true, Some(expr.to_string())),
            CellPayload::Literal(_) => (false, None),
        };

        let excel_formula = self.lowered_map.get(&cell_id).map(ToString::to_string);
        let formatted_value = Some(self.format_value(
            &evaluated_value,
            cell_node.format,
            cell_node.decimals,
            cell_node.currency,
        ));
        let precedents = self
            .graph
            .dependencies_of(&cell_id)
            .into_iter()
            .map(|dep| {
                let (sheet_address, value, formatted_value, _, _) =
                    self.get_node_display_metadata(dep);
                CellNeighborInspection {
                    cell_id: dep.clone(),
                    sheet_address,
                    value,
                    formatted_value,
                }
            })
            .collect();
        let dependents = self
            .graph
            .dependents_of(&cell_id)
            .into_iter()
            .map(|dep| {
                let (sheet_address, value, formatted_value, _, _) =
                    self.get_node_display_metadata(dep);
                CellNeighborInspection {
                    cell_id: dep.clone(),
                    sheet_address,
                    value,
                    formatted_value,
                }
            })
            .collect();

        Ok(CellInspection {
            coordinate: cell_id,
            sheet: cell_node.sheet.clone(),
            physical_address,
            evaluated_value,
            formatted_value,
            format: cell_node.format,
            decimals: cell_node.decimals,
            currency: cell_node.currency,
            is_highlight: cell_node.is_highlight,
            shade: cell_node.shade,
            indent: cell_node.indent,
            is_formula,
            formula_expr,
            excel_formula,
            note: cell_node.note.clone(),
            precedents,
            dependents,
        })
    }

    /// Inspects an entire 2D table grid with columns, rows, and cell records.
    ///
    /// # Errors
    /// Returns [`InspectionError::TableNotFound`] if the table does not exist in the model.
    pub fn inspect_table(&self, table: &TableId) -> Result<TableInspection, InspectionError> {
        let table_spec = self
            .tables
            .get(table)
            .ok_or_else(|| InspectionError::TableNotFound(table.clone()))?;

        let sheet = self
            .symbol_table
            .get_sheet(table)
            .cloned()
            .ok_or_else(|| InspectionError::TableNotFound(table.clone()))?;

        let columns = table_spec
            .columns
            .iter()
            .map(|col| match col {
                crate::model::table::ColumnSpec::Data(d) => ColumnInspection {
                    id: Some(d.id.clone()),
                    group: d.group.clone(),
                    headers: d.headers.clone(),
                    is_gutter: false,
                    is_descriptor: d.role.is_descriptor(),
                    style: Some(d.style.unwrap_or(SemanticStyle::Data)),
                    shade: d.shade.filter(|s| !s.is_none()),
                },
                crate::model::table::ColumnSpec::Gutter => ColumnInspection {
                    id: None,
                    group: None,
                    headers: Vec::new(),
                    is_gutter: true,
                    is_descriptor: false,
                    style: None,
                    shade: None,
                },
            })
            .collect();

        let rows = table_spec
            .rows
            .iter()
            .map(|row| match row {
                crate::model::table::RowSpec::Data(d) => {
                    let indent = self.row_max_indent(table_spec, &d.id);
                    RowInspection {
                        id: Some(d.id.clone()),
                        section_title: None,
                        is_section_header: false,
                        is_gutter: false,
                        indent,
                        style: Some(d.style.unwrap_or(SemanticStyle::Data)),
                        shade: d.shade.filter(|s| !s.is_none()),
                        note: None,
                    }
                }
                crate::model::table::RowSpec::SectionHeader(s) => RowInspection {
                    id: None,
                    section_title: Some(s.title.clone()),
                    is_section_header: true,
                    is_gutter: false,
                    indent: s.indent.unwrap_or(0),
                    style: None,
                    shade: None,
                    note: s.note.clone(),
                },
                crate::model::table::RowSpec::Gutter => RowInspection {
                    id: None,
                    section_title: None,
                    is_section_header: false,
                    is_gutter: true,
                    indent: 0,
                    style: None,
                    shade: None,
                    note: None,
                },
            })
            .collect();

        let mut cells = IndexMap::new();
        for row in &table_spec.rows {
            let Some(row_id) = row.id() else { continue };
            for col in &table_spec.columns {
                let Some(col_id) = col.id() else { continue };
                let cell_id = CellId::new(table.clone(), row_id.clone(), col_id.clone());
                let cell_node = self
                    .grid
                    .get(&cell_id)
                    .ok_or_else(|| InspectionError::CellNotFound(cell_id.clone()))?;

                let physical_coord = self
                    .layout_map
                    .get_cell(&cell_id)
                    .ok_or_else(|| InspectionError::CellNotFound(cell_id.clone()))?;

                let value = self
                    .evaluated
                    .get_cell(&cell_id)
                    .cloned()
                    .unwrap_or(CellValue::Empty);

                let formatted_value = Some(self.format_value(
                    &value,
                    cell_node.format,
                    cell_node.decimals,
                    cell_node.currency,
                ));

                let (is_formula, formula_expr) = match &cell_node.payload {
                    CellPayload::Formula(expr) => (true, Some(expr.to_string())),
                    CellPayload::Literal(_) => (false, None),
                };

                let excel_formula = self.lowered_map.get(&cell_id).map(ToString::to_string);

                cells.insert(
                    cell_id,
                    TableCellInfo {
                        row: row_id.clone(),
                        col: col_id.clone(),
                        value,
                        formatted_value,
                        is_formula,
                        formula_expr,
                        excel_formula,
                        physical_a1: physical_coord.a1.clone(),
                        format: cell_node.format,
                        decimals: cell_node.decimals,
                        currency: cell_node.currency,
                        note: cell_node.note.clone(),
                    },
                );
            }
        }

        Ok(TableInspection {
            table_id: table.clone(),
            title: table_spec.title.clone(),
            subtitles: table_spec.subtitles.clone(),
            sheet,
            format_defaults: self.theme.number_formats.defaults.clone(),
            columns,
            rows,
            cells,
        })
    }

    /// Inspects an entire physical worksheet grid compositing all tables placed on it.
    ///
    /// # Errors
    /// Returns [`InspectionError::SheetNotFound`] if the sheet does not exist in the model, or
    /// [`InspectionError::TableNotFound`] if a placed table has inconsistent header placement metadata
    /// (inverted `header_row_range` or mismatched `col_spans`).
    pub fn inspect_sheet(&self, sheet: &SheetId) -> Result<SheetInspection, InspectionError> {
        let sheet_spec = self
            .manifest
            .sheets
            .iter()
            .find(|s| s.name == sheet.as_str())
            .ok_or_else(|| InspectionError::SheetNotFound(sheet.clone()))?;

        let sheet_layout = self
            .layout_map
            .get_sheet(sheet)
            .ok_or_else(|| InspectionError::SheetNotFound(sheet.clone()))?;

        let mut sheet_tables = Vec::new();
        for table_id in sheet_spec.table_ids() {
            if let Some(table_spec) = self.tables.get(table_id) {
                sheet_tables.push(table_spec);
            }
        }

        if sheet_tables.is_empty() {
            return Ok(SheetInspection {
                sheet_id: sheet.clone(),
                title: sheet_spec.name.clone(),
                tables: Vec::new(),
                min_col: 0,
                max_col: 0,
                min_row: 0,
                max_row: 0,
                col_widths: sheet_layout.col_widths.clone(),
                rows: Vec::new(),
            });
        }

        let min_col = sheet_tables
            .iter()
            .filter_map(|t| self.layout_map.get_table(&t.id).map(|p| p.start_col))
            .min()
            .unwrap_or(0);
        let max_col = sheet_tables
            .iter()
            .filter_map(|t| self.layout_map.get_table(&t.id).map(|p| p.end_col))
            .max()
            .unwrap_or(0);
        let min_row = sheet_tables
            .iter()
            .filter_map(|t| self.layout_map.get_table(&t.id).map(|p| p.start_row))
            .min()
            .unwrap_or(0);
        let max_row = sheet_tables
            .iter()
            .filter_map(|t| self.layout_map.get_table(&t.id).map(|p| p.end_row))
            .max()
            .unwrap_or(0);

        let mut cells_map: IndexMap<(u32, u32), SheetCellInspection> = IndexMap::new();

        for table in &sheet_tables {
            let Some(placement) = self.layout_map.get_table(&table.id) else {
                continue;
            };

            // 1. Title Banner
            if let (Some(title_row), Some(title_end_col)) =
                (placement.title_row, placement.title_end_col)
                && !table.title.trim().is_empty()
            {
                for col in placement.start_col..=title_end_col {
                    let physical_a1 = coordinate_to_a1(col, title_row)
                        .unwrap_or_else(|_| format!("R{title_row}C{col}"));
                    if col == placement.start_col {
                        cells_map.insert(
                            (title_row, col),
                            SheetCellInspection {
                                physical_col: col,
                                physical_a1,
                                table_id: Some(table.id.clone()),
                                row_id: None,
                                col_id: None,
                                kind: SheetCellKind::TableTitle,
                                is_descriptor: false,
                                value: CellValue::Text(table.title.clone()),
                                formatted_value: Some(table.title.clone()),
                                formula_expr: None,
                                excel_formula: None,
                            },
                        );
                    } else {
                        cells_map.insert(
                            (title_row, col),
                            SheetCellInspection {
                                physical_col: col,
                                physical_a1,
                                table_id: Some(table.id.clone()),
                                row_id: None,
                                col_id: None,
                                kind: SheetCellKind::TableTitle,
                                is_descriptor: false,
                                value: CellValue::Empty,
                                formatted_value: None,
                                formula_expr: None,
                                excel_formula: None,
                            },
                        );
                    }
                }
            }

            // 2. Subtitle Banners
            if let Some((subtitle_start_row, _)) = placement.subtitle_row_range {
                for (idx, subtitle) in table.subtitles.iter().enumerate() {
                    let subtitle_row = subtitle_start_row + idx as u32;
                    for col in placement.start_col..=placement.end_col {
                        let physical_a1 = coordinate_to_a1(col, subtitle_row)
                            .unwrap_or_else(|_| format!("R{subtitle_row}C{col}"));
                        if col == placement.start_col {
                            cells_map.insert(
                                (subtitle_row, col),
                                SheetCellInspection {
                                    physical_col: col,
                                    physical_a1,
                                    table_id: Some(table.id.clone()),
                                    row_id: None,
                                    col_id: None,
                                    kind: SheetCellKind::TableSubtitle,
                                    is_descriptor: false,
                                    value: CellValue::Text(subtitle.clone()),
                                    formatted_value: Some(subtitle.clone()),
                                    formula_expr: None,
                                    excel_formula: None,
                                },
                            );
                        } else {
                            cells_map.insert(
                                (subtitle_row, col),
                                SheetCellInspection {
                                    physical_col: col,
                                    physical_a1,
                                    table_id: Some(table.id.clone()),
                                    row_id: None,
                                    col_id: None,
                                    kind: SheetCellKind::TableSubtitle,
                                    is_descriptor: false,
                                    value: CellValue::Empty,
                                    formatted_value: None,
                                    formula_expr: None,
                                    excel_formula: None,
                                },
                            );
                        }
                    }
                }
            }

            // 3. Title Gutter
            if let Some(gutter_row) = placement.title_gutter_row {
                for col in placement.start_col..=placement.end_col {
                    let physical_a1 = coordinate_to_a1(col, gutter_row)
                        .unwrap_or_else(|_| format!("R{gutter_row}C{col}"));
                    cells_map.insert(
                        (gutter_row, col),
                        SheetCellInspection {
                            physical_col: col,
                            physical_a1,
                            table_id: Some(table.id.clone()),
                            row_id: None,
                            col_id: None,
                            kind: SheetCellKind::Gutter,
                            is_descriptor: false,
                            value: CellValue::Empty,
                            formatted_value: None,
                            formula_expr: None,
                            excel_formula: None,
                        },
                    );
                }
            }

            // 4. Multi-tier Column Headers
            let header_tiers = resolve_header_tiers(table, placement)
                .ok_or_else(|| InspectionError::TableNotFound(table.id.clone()))?;
            for tier in &header_tiers {
                let tier_row = tier.physical_row;
                for cell in &tier.cells {
                    let (col, anchor_text) = match cell.content {
                        HeaderCellContent::Gutter => {
                            for physical_col in cell.phys_start..=cell.phys_end {
                                let physical_a1 = coordinate_to_a1(physical_col, tier_row)
                                    .unwrap_or_else(|_| format!("R{tier_row}C{physical_col}"));
                                cells_map.insert(
                                    (tier_row, physical_col),
                                    SheetCellInspection {
                                        physical_col,
                                        physical_a1,
                                        table_id: Some(table.id.clone()),
                                        row_id: None,
                                        col_id: None,
                                        kind: SheetCellKind::Gutter,
                                        is_descriptor: false,
                                        value: CellValue::Empty,
                                        formatted_value: None,
                                        formula_expr: None,
                                        excel_formula: None,
                                    },
                                );
                            }
                            continue;
                        }
                        HeaderCellContent::GroupBannerAnchor { col, label } => (col, Some(label)),
                        HeaderCellContent::GroupBannerContinuation { col } => (col, None),
                        HeaderCellContent::ColumnHeader { col, label } => {
                            let text = match label {
                                Some(text) => Some(text),
                                None => match tier.position {
                                    HeaderTierPosition::Bottom => Some(col.id.as_str()),
                                    HeaderTierPosition::Upper => None,
                                },
                            };
                            (col, text)
                        }
                    };

                    let is_descriptor = col.role.is_descriptor();
                    for physical_col in cell.phys_start..=cell.phys_end {
                        let text = if physical_col == cell.phys_start {
                            anchor_text
                        } else {
                            None
                        };
                        let physical_a1 = coordinate_to_a1(physical_col, tier_row)
                            .unwrap_or_else(|_| format!("R{tier_row}C{physical_col}"));
                        cells_map.insert(
                            (tier_row, physical_col),
                            SheetCellInspection {
                                physical_col,
                                physical_a1,
                                table_id: Some(table.id.clone()),
                                row_id: None,
                                col_id: Some(col.id.clone()),
                                kind: SheetCellKind::ColumnHeader,
                                is_descriptor,
                                value: text
                                    .map_or(CellValue::Empty, |s| CellValue::Text(s.to_string())),
                                formatted_value: text.map(str::to_string),
                                formula_expr: None,
                                excel_formula: None,
                            },
                        );
                    }
                }
            }

            // 5. Body Rows
            let mut current_row = placement.body_row_range.0;
            for row_spec in &table.rows {
                match row_spec {
                    RowSpec::Gutter => {
                        for physical_col in placement.start_col..=placement.end_col {
                            let physical_a1 = coordinate_to_a1(physical_col, current_row)
                                .unwrap_or_else(|_| format!("R{current_row}C{physical_col}"));
                            cells_map.insert(
                                (current_row, physical_col),
                                SheetCellInspection {
                                    physical_col,
                                    physical_a1,
                                    table_id: Some(table.id.clone()),
                                    row_id: None,
                                    col_id: None,
                                    kind: SheetCellKind::Gutter,
                                    is_descriptor: false,
                                    value: CellValue::Empty,
                                    formatted_value: None,
                                    formula_expr: None,
                                    excel_formula: None,
                                },
                            );
                        }
                        current_row += 1;
                    }
                    RowSpec::SectionHeader(s) => {
                        for physical_col in placement.start_col..=placement.end_col {
                            let physical_a1 = coordinate_to_a1(physical_col, current_row)
                                .unwrap_or_else(|_| format!("R{current_row}C{physical_col}"));
                            if physical_col == placement.start_col {
                                cells_map.insert(
                                    (current_row, physical_col),
                                    SheetCellInspection {
                                        physical_col,
                                        physical_a1,
                                        table_id: Some(table.id.clone()),
                                        row_id: None,
                                        col_id: None,
                                        kind: SheetCellKind::SectionHeader,
                                        is_descriptor: false,
                                        value: CellValue::Text(s.title.clone()),
                                        formatted_value: Some(s.title.clone()),
                                        formula_expr: None,
                                        excel_formula: None,
                                    },
                                );
                            } else {
                                cells_map.insert(
                                    (current_row, physical_col),
                                    SheetCellInspection {
                                        physical_col,
                                        physical_a1,
                                        table_id: Some(table.id.clone()),
                                        row_id: None,
                                        col_id: None,
                                        kind: SheetCellKind::SectionHeader,
                                        is_descriptor: false,
                                        value: CellValue::Empty,
                                        formatted_value: None,
                                        formula_expr: None,
                                        excel_formula: None,
                                    },
                                );
                            }
                        }
                        current_row += 1;
                    }
                    RowSpec::Data(data_row) => {
                        for (c_idx, col_spec) in table.columns.iter().enumerate() {
                            let Some(&(phys_start, phys_end)) = placement.col_spans.get(c_idx)
                            else {
                                continue;
                            };
                            match col_spec {
                                ColumnSpec::Gutter => {
                                    for physical_col in phys_start..=phys_end {
                                        let physical_a1 =
                                            coordinate_to_a1(physical_col, current_row)
                                                .unwrap_or_else(|_| {
                                                    format!("R{current_row}C{physical_col}")
                                                });
                                        cells_map.insert(
                                            (current_row, physical_col),
                                            SheetCellInspection {
                                                physical_col,
                                                physical_a1,
                                                table_id: Some(table.id.clone()),
                                                row_id: Some(data_row.id.clone()),
                                                col_id: None,
                                                kind: SheetCellKind::Gutter,
                                                is_descriptor: false,
                                                value: CellValue::Empty,
                                                formatted_value: None,
                                                formula_expr: None,
                                                excel_formula: None,
                                            },
                                        );
                                    }
                                }
                                ColumnSpec::Data(data_col) => {
                                    let cell_id = CellId::new(
                                        table.id.clone(),
                                        data_row.id.clone(),
                                        data_col.id.clone(),
                                    );
                                    let cell_node = self.grid.get(&cell_id);
                                    let value = self
                                        .evaluated
                                        .get_cell(&cell_id)
                                        .cloned()
                                        .unwrap_or(CellValue::Empty);
                                    let (format, decimals, currency) = cell_node
                                        .map_or((None, None, None), |n| {
                                            (n.format, n.decimals, n.currency)
                                        });
                                    let formatted_value =
                                        Some(self.format_value(&value, format, decimals, currency));
                                    let (formula_expr, excel_formula) = match cell_node
                                        .map(|n| &n.payload)
                                    {
                                        Some(CellPayload::Formula(expr)) => (
                                            Some(expr.to_string()),
                                            self.lowered_map.get(&cell_id).map(ToString::to_string),
                                        ),
                                        Some(CellPayload::Literal(_)) | None => (None, None),
                                    };
                                    let start_a1 = coordinate_to_a1(phys_start, current_row)
                                        .unwrap_or_else(|_| format!("R{current_row}C{phys_start}"));
                                    cells_map.insert(
                                        (current_row, phys_start),
                                        SheetCellInspection {
                                            physical_col: phys_start,
                                            physical_a1: start_a1,
                                            table_id: Some(table.id.clone()),
                                            row_id: Some(data_row.id.clone()),
                                            col_id: Some(data_col.id.clone()),
                                            kind: SheetCellKind::Data,
                                            is_descriptor: data_col.role.is_descriptor(),
                                            value,
                                            formatted_value,
                                            formula_expr,
                                            excel_formula,
                                        },
                                    );
                                    for physical_col in (phys_start + 1)..=phys_end {
                                        let physical_a1 =
                                            coordinate_to_a1(physical_col, current_row)
                                                .unwrap_or_else(|_| {
                                                    format!("R{current_row}C{physical_col}")
                                                });
                                        cells_map.insert(
                                            (current_row, physical_col),
                                            SheetCellInspection {
                                                physical_col,
                                                physical_a1,
                                                table_id: Some(table.id.clone()),
                                                row_id: Some(data_row.id.clone()),
                                                col_id: Some(data_col.id.clone()),
                                                kind: SheetCellKind::Overflow,
                                                is_descriptor: data_col.role.is_descriptor(),
                                                value: CellValue::Empty,
                                                formatted_value: None,
                                                formula_expr: None,
                                                excel_formula: None,
                                            },
                                        );
                                    }
                                }
                            }
                        }
                        current_row += 1;
                    }
                }
            }
        }

        let mut rows = Vec::with_capacity((max_row - min_row + 1) as usize);
        for r in min_row..=max_row {
            let mut row_cells = Vec::with_capacity((max_col - min_col + 1) as usize);
            for c in min_col..=max_col {
                if let Some(cell) = cells_map.swap_remove(&(r, c)) {
                    row_cells.push(cell);
                } else {
                    let physical_a1 =
                        coordinate_to_a1(c, r).unwrap_or_else(|_| format!("R{r}C{c}"));
                    row_cells.push(SheetCellInspection {
                        physical_col: c,
                        physical_a1,
                        table_id: None,
                        row_id: None,
                        col_id: None,
                        kind: SheetCellKind::Empty,
                        is_descriptor: false,
                        value: CellValue::Empty,
                        formatted_value: None,
                        formula_expr: None,
                        excel_formula: None,
                    });
                }
            }
            rows.push(SheetRowInspection {
                physical_row: r,
                excel_row: r + 1,
                cells: row_cells,
            });
        }

        let tables = sheet_tables.iter().map(|t| t.id.clone()).collect();
        Ok(SheetInspection {
            sheet_id: sheet.clone(),
            title: sheet_spec.name.clone(),
            tables,
            min_col,
            max_col,
            min_row,
            max_row,
            col_widths: sheet_layout.col_widths.clone(),
            rows,
        })
    }

    /// Queries upstream calculation precedents for a cell, returning a hierarchical tree or flat BFS trace.
    ///
    /// # Errors
    /// Returns [`InspectionError::InvalidOption`] if `options` violate depth/recursive invariants,
    /// or [`InspectionError::CellNotFound`] if the cell does not exist in the model grid.
    pub fn precedents_of(
        &self,
        cell: &CellId,
        options: &DependencyTraceOptions,
    ) -> Result<DependencyTree, InspectionError> {
        self.build_dependency_tree(cell, options, DependencyGraph::dependencies_of)
    }

    /// Queries downstream blast-radius dependents for a cell, returning a hierarchical tree or flat BFS trace.
    ///
    /// # Errors
    /// Returns [`InspectionError::InvalidOption`] if `options` violate depth/recursive invariants,
    /// or [`InspectionError::CellNotFound`] if the cell does not exist in the model grid.
    pub fn dependents_of(
        &self,
        cell: &CellId,
        options: &DependencyTraceOptions,
    ) -> Result<DependencyTree, InspectionError> {
        self.build_dependency_tree(cell, options, DependencyGraph::dependents_of)
    }

    fn build_dependency_tree<'a, F>(
        &'a self,
        cell: &CellId,
        options: &DependencyTraceOptions,
        neighbors_fn: F,
    ) -> Result<DependencyTree, InspectionError>
    where
        F: Fn(&'a DependencyGraph, &CellId) -> Vec<&'a CellId>,
    {
        if options.max_depth == Some(0) {
            return Err(InspectionError::InvalidOption {
                reason: "Invalid dependency trace option 'max_depth': expected a positive integer (>= 1)"
                    .to_string(),
            });
        }
        if options.recursive == Some(false) && options.max_depth.is_some_and(|d| d > 1) {
            return Err(InspectionError::InvalidOption {
                reason: "Conflicting dependency trace options: 'max_depth' > 1 cannot be combined with 'recursive: false'"
                    .to_string(),
            });
        }

        if !self.grid.contains(cell) {
            return Err(InspectionError::CellNotFound(cell.clone()));
        }

        let depth_limit = match (options.recursive, options.max_depth) {
            (Some(false), None | Some(_)) => Some(1),
            (Some(true), limit) => limit,
            (None, Some(limit)) => Some(limit),
            (None, None) => Some(1),
        };

        let direct = neighbors_fn(&self.graph, cell);
        let direct_count = direct.len();

        // Compute true full-DAG transitive reachability (excluding `root`), independent of depth limit.
        let mut full_reachable: HashSet<&'a CellId> = HashSet::new();
        let mut full_queue: VecDeque<&'a CellId> = VecDeque::new();
        for &dep in &direct {
            if dep != cell && full_reachable.insert(dep) {
                full_queue.push_back(dep);
            }
        }
        while let Some(curr) = full_queue.pop_front() {
            for next_dep in neighbors_fn(&self.graph, curr) {
                if next_dep != cell && full_reachable.insert(next_dep) {
                    full_queue.push_back(next_dep);
                }
            }
        }
        let transitive_count = full_reachable.len();

        match options.format {
            DependencyTraceFormat::Flat => {
                let mut reached: IndexMap<&'a CellId, usize> = IndexMap::new();
                let mut queue: VecDeque<(&'a CellId, usize)> = VecDeque::new();
                for dep in direct {
                    if dep != cell && !reached.contains_key(dep) {
                        reached.insert(dep, 1);
                        queue.push_back((dep, 1));
                    }
                }
                while let Some((curr, depth)) = queue.pop_front() {
                    if depth_limit.is_some_and(|limit| depth >= limit) {
                        continue;
                    }
                    for next_dep in neighbors_fn(&self.graph, curr) {
                        if next_dep != cell && !reached.contains_key(next_dep) {
                            reached.insert(next_dep, depth + 1);
                            queue.push_back((next_dep, depth + 1));
                        }
                    }
                }

                let mut nodes = Vec::with_capacity(reached.len());
                for (&target, &depth) in &reached {
                    let (sheet_address, value, formatted_value, formula_expr, excel_formula) =
                        self.get_node_display_metadata(target);
                    let truncation = if depth_limit.is_some_and(|limit| depth == limit)
                        && neighbors_fn(&self.graph, target)
                            .into_iter()
                            .any(|n| n != cell && !reached.contains_key(n))
                    {
                        DependencyTruncation::MaxDepth
                    } else {
                        DependencyTruncation::None
                    };
                    nodes.push(DependencyNode {
                        cell_id: target.clone(),
                        sheet_address,
                        value,
                        formatted_value,
                        formula_expr,
                        excel_formula,
                        depth,
                        truncation,
                        children: Vec::new(),
                    });
                }

                Ok(DependencyTree {
                    root: cell.clone(),
                    direct_count,
                    transitive_count,
                    nodes,
                })
            }
            DependencyTraceFormat::Tree => {
                struct TraversalFrame<'a> {
                    node: DependencyNode,
                    remaining_neighbors: std::vec::IntoIter<&'a CellId>,
                }

                let mut expanded: HashSet<CellId> = HashSet::new();
                expanded.insert(cell.clone());

                let mut step_node = |target: &'a CellId,
                                     depth: usize|
                 -> (
                    DependencyNode,
                    Option<std::vec::IntoIter<&'a CellId>>,
                ) {
                    let (sheet_address, value, formatted_value, formula_expr, excel_formula) =
                        self.get_node_display_metadata(target);

                    if expanded.contains(target) {
                        return (
                            DependencyNode {
                                cell_id: target.clone(),
                                sheet_address,
                                value,
                                formatted_value,
                                formula_expr,
                                excel_formula,
                                depth,
                                truncation: DependencyTruncation::AlreadyExpanded,
                                children: Vec::new(),
                            },
                            None,
                        );
                    }

                    let deps = neighbors_fn(&self.graph, target);
                    if deps.is_empty() {
                        expanded.insert(target.clone());
                        return (
                            DependencyNode {
                                cell_id: target.clone(),
                                sheet_address,
                                value,
                                formatted_value,
                                formula_expr,
                                excel_formula,
                                depth,
                                truncation: DependencyTruncation::None,
                                children: Vec::new(),
                            },
                            None,
                        );
                    }

                    if depth_limit.is_some_and(|limit| depth >= limit) {
                        return (
                            DependencyNode {
                                cell_id: target.clone(),
                                sheet_address,
                                value,
                                formatted_value,
                                formula_expr,
                                excel_formula,
                                depth,
                                truncation: DependencyTruncation::MaxDepth,
                                children: Vec::new(),
                            },
                            None,
                        );
                    }

                    expanded.insert(target.clone());
                    (
                        DependencyNode {
                            cell_id: target.clone(),
                            sheet_address,
                            value,
                            formatted_value,
                            formula_expr,
                            excel_formula,
                            depth,
                            truncation: DependencyTruncation::None,
                            children: Vec::with_capacity(deps.len()),
                        },
                        Some(deps.into_iter()),
                    )
                };

                let mut nodes = Vec::with_capacity(direct_count);
                let mut stack: Vec<TraversalFrame<'a>> = Vec::new();

                for top_dep in direct {
                    let (top_node, maybe_iter) = step_node(top_dep, 1);
                    let Some(remaining_neighbors) = maybe_iter else {
                        nodes.push(top_node);
                        continue;
                    };

                    stack.push(TraversalFrame {
                        node: top_node,
                        remaining_neighbors,
                    });

                    while let Some(mut frame) = stack.pop() {
                        if let Some(next_dep) = frame.remaining_neighbors.next() {
                            let child_depth = frame.node.depth + 1;
                            stack.push(frame);
                            let (child_node, child_iter) = step_node(next_dep, child_depth);
                            if let Some(remaining_neighbors) = child_iter {
                                stack.push(TraversalFrame {
                                    node: child_node,
                                    remaining_neighbors,
                                });
                            } else if let Some(parent) = stack.last_mut() {
                                parent.node.children.push(child_node);
                            }
                        } else if let Some(parent) = stack.last_mut() {
                            parent.node.children.push(frame.node);
                        } else {
                            nodes.push(frame.node);
                        }
                    }
                }

                Ok(DependencyTree {
                    root: cell.clone(),
                    direct_count,
                    transitive_count,
                    nodes,
                })
            }
        }
    }

    pub(super) fn row_max_indent(&self, table: &TableSpec, row_id: &RowId) -> u8 {
        table
            .columns
            .iter()
            .filter_map(ColumnSpec::id)
            .filter_map(|col_id| {
                let cell_id = CellId::new(table.id.clone(), row_id.clone(), col_id.clone());
                self.grid.get(&cell_id).map(|cell| cell.indent)
            })
            .max()
            .unwrap_or(0)
    }

    pub(super) fn format_value(
        &self,
        value: &CellValue,
        format: Option<FormatPreset>,
        decimals: Option<u32>,
        currency: Option<CurrencyCode>,
    ) -> String {
        self.format_value_with_unit(value, format, decimals, currency, None)
    }

    pub(super) fn format_value_with_unit(
        &self,
        value: &CellValue,
        format: Option<FormatPreset>,
        decimals: Option<u32>,
        currency: Option<CurrencyCode>,
        unit: Option<&str>,
    ) -> String {
        let effective_decimals =
            resolve_effective_decimals(format, decimals, Some(&self.theme.number_formats.defaults));
        format_cell_value_with_unit(value, format, effective_decimals, currency, unit)
    }

    fn get_node_display_metadata(
        &self,
        cell_id: &CellId,
    ) -> (
        String,
        Option<CellValue>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) {
        let sheet_address = self
            .layout_map
            .get_cell(cell_id)
            .map(|c| format_sheet_address(&c.sheet, &c.a1))
            .unwrap_or_default();
        let value = self.evaluated.get_cell(cell_id).cloned();
        let formatted_value = value.as_ref().map(|v| {
            let (format, decimals, currency) = self
                .grid
                .get(cell_id)
                .map(|cell| (cell.format, cell.decimals, cell.currency))
                .unwrap_or((None, None, None));
            self.format_value(v, format, decimals, currency)
        });
        let formula_expr = self.grid.get(cell_id).and_then(|node| match &node.payload {
            CellPayload::Formula(expr) => Some(expr.to_string()),
            CellPayload::Literal(_) => None,
        });
        let excel_formula = self.lowered_map.get(cell_id).map(ToString::to_string);
        (
            sheet_address,
            value,
            formatted_value,
            formula_expr,
            excel_formula,
        )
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
        let (table_id, row_id, col_id) = parse_coordinate_tokens(target, row, col)?;
        Ok(CellId::new(table_id, row_id, col_id))
    }
}

/// Parses a single shorthand axis identifier (single-quoted `'...'` or bare ASCII `[A-Za-z0-9_]+`),
/// returning `(axis_id, remaining_slice)`.
fn parse_shorthand_axis_key(input: &str) -> Option<(&str, &str)> {
    let cursor = input.trim_start();
    if let Some(after_open) = cursor.strip_prefix('\'') {
        let (inner, after_close) = after_open.split_once('\'')?;
        if inner.trim().is_empty() {
            return None;
        }
        return Some((inner, after_close));
    }

    let word_len = cursor
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    if word_len == 0 {
        return None;
    }
    let (word, rest) = cursor.split_at(word_len);
    Some((word, rest))
}

/// Parses user-facing shorthand coordinate syntax `Table[row, col]` or `Table['row', 'col']`
/// from an outer-trimmed coordinate string.
fn parse_shorthand_coordinate(input: &str) -> Option<(TableId, RowId, ColId)> {
    let (table_part, rest) = input.split_once('[')?;
    let table_name = table_part.trim_end();
    if !is_valid_table_id(table_name) {
        return None;
    }

    let (row_key, rest) = parse_shorthand_axis_key(rest)?;
    let rest = rest.trim_start().strip_prefix(',')?;
    let (col_key, rest) = parse_shorthand_axis_key(rest)?;
    let rest = rest.trim_start().strip_prefix(']')?;
    if !rest.is_empty() {
        return None;
    }

    Some((
        TableId::from(table_name),
        RowId::from(row_key),
        ColId::from(col_key),
    ))
}

/// Parses coordinate arguments from either 3 positional tokens or 1 canonical/shorthand IR string.
///
/// Supported formats:
/// - 3 tokens: `("IncomeStatement", Some("cogs"), Some("y2024e"))`
/// - Canonical IR string: `("IncomeStatement[\"cogs\", \"y2024e\"]", None, None)`
/// - Shorthand IR string (single-quoted or unquoted ASCII word IDs): `("IncomeStatement[cogs, y2024e]", None, None)`
pub fn parse_coordinate_tokens(
    target: &str,
    row: Option<&str>,
    col: Option<&str>,
) -> Result<(TableId, RowId, ColId), InspectionError> {
    match (row, col) {
        (Some(r), Some(c)) => {
            if !is_valid_table_id(target) || r.trim().is_empty() || c.trim().is_empty() {
                return Err(InspectionError::InvalidCoordinate(format!(
                    "{target} {r} {c}"
                )));
            }
            Ok((TableId::from(target), RowId::from(r), ColId::from(c)))
        }
        (None, None) => {
            let trimmed = target.trim();
            if let Some(coords) = crate::expr::parser::parse_canonical_coordinate(trimmed) {
                return Ok(coords);
            }
            parse_shorthand_coordinate(trimmed)
                .ok_or_else(|| InspectionError::InvalidCoordinate(target.to_string()))
        }
        (Some(r), None) => Err(InspectionError::InvalidCoordinate(format!("{target} {r}"))),
        (None, Some(c)) => Err(InspectionError::InvalidCoordinate(format!("{target} {c}"))),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
mod tests {
    use super::*;

    #[test]
    fn test_parse_coordinate_tokens_three_args() {
        let (table, row, col) =
            parse_coordinate_tokens("IncomeStatement", Some("cogs"), Some("y2024e"))
                .expect("valid 3-arg coordinate");
        assert_eq!(table.as_str(), "IncomeStatement");
        assert_eq!(row.as_str(), "cogs");
        assert_eq!(col.as_str(), "y2024e");
    }

    #[test]
    fn test_parse_coordinate_tokens_canonical_ir() {
        let (table, row, col) =
            parse_coordinate_tokens("IncomeStatement[\"cogs\", \"y2024e\"]", None, None)
                .expect("valid canonical IR coordinate");
        assert_eq!(table.as_str(), "IncomeStatement");
        assert_eq!(row.as_str(), "cogs");
        assert_eq!(col.as_str(), "y2024e");
    }

    #[test]
    fn test_parse_coordinate_tokens_unquoted_ir() {
        let (table, row, col) =
            parse_coordinate_tokens("IncomeStatement[cogs, y2024e]", None, None)
                .expect("valid unquoted IR coordinate");
        assert_eq!(table.as_str(), "IncomeStatement");
        assert_eq!(row.as_str(), "cogs");
        assert_eq!(col.as_str(), "y2024e");
    }

    #[test]
    fn test_parse_coordinate_tokens_single_quoted_ir() {
        let (table, row, col) =
            parse_coordinate_tokens("IncomeStatement['cogs', 'y2024e']", None, None)
                .expect("valid single-quoted IR coordinate");
        assert_eq!(table.as_str(), "IncomeStatement");
        assert_eq!(row.as_str(), "cogs");
        assert_eq!(col.as_str(), "y2024e");
    }

    #[test]
    fn test_parse_coordinate_tokens_invalid_partial_args() {
        let err = parse_coordinate_tokens("IncomeStatement", Some("cogs"), None).unwrap_err();
        assert!(
            matches!(err, InspectionError::InvalidCoordinate(ref repr) if repr == "IncomeStatement cogs")
        );

        let err2 = parse_coordinate_tokens("IncomeStatement", None, None).unwrap_err();
        assert!(
            matches!(err2, InspectionError::InvalidCoordinate(ref repr) if repr == "IncomeStatement")
        );
    }

    #[test]
    fn test_parse_coordinate_tokens_invalid_ir_syntax() {
        let err = parse_coordinate_tokens("IncomeStatement[cogs]", None, None).unwrap_err();
        assert!(matches!(err, InspectionError::InvalidCoordinate(_)));

        let err2 = parse_coordinate_tokens("IncomeStatement[cogs, y2024e, extra]", None, None)
            .unwrap_err();
        assert!(matches!(err2, InspectionError::InvalidCoordinate(_)));
    }

    #[test]
    fn test_parse_coordinate_tokens_rejects_parens_quoted_tables_and_expressions() {
        for bad_one_arg in [
            "(T1[\"r1\", \"c1\"])",
            "((T1[\"r1\", \"c1\"]))",
            "(T1[r1, c1])",
            "'T1'[r1, c1]",
            "'T1'['r1', 'c1']",
            "\"T1\"[r1, c1]",
            "\"T1\"[\"r1\", \"c1\"]",
            "T1[a + b, c * d]",
            "T1[a+b, c*d]",
            "T1[a - b, c / d]",
            "T1[foo bar, c1]",
            "T1[r1, c1] + 1",
            "T1[\"r1\", \"c1\"] + 1",
            "T1[\"r1\", 'c1']",
            "T1[\"r1\", c1]",
            "T1[\"\", \"c1\"]",
            "T1[\"r1\", \"\"]",
            "T1[\"r1\", \"   \"]",
            "T1['', 'c1']",
            "T1['   ', 'c1']",
            "T1['r1', '   ']",
            "T1[café, c1]",
            "T1[東京, c1]",
            "T1['r1, c1]",
            "T1[r1, c1]]",
        ] {
            let err = parse_coordinate_tokens(bad_one_arg, None, None).unwrap_err();
            assert!(
                matches!(err, InspectionError::InvalidCoordinate(_)),
                "expected InvalidCoordinate for {bad_one_arg:?}, got {err:?}"
            );
        }

        for bad_table in ["\"T1\"", "'T1'", " T1 "] {
            let err = parse_coordinate_tokens(bad_table, Some("r1"), Some("c1")).unwrap_err();
            assert!(
                matches!(err, InspectionError::InvalidCoordinate(_)),
                "expected InvalidCoordinate for 3-arg table {bad_table:?}, got {err:?}"
            );
        }

        let err = parse_coordinate_tokens("T1", Some("r1"), Some("   ")).unwrap_err();
        assert!(matches!(err, InspectionError::InvalidCoordinate(_)));
    }

    #[test]
    fn test_parse_coordinate_tokens_trimmed_escaped_and_single_quoted_commas() {
        for input in [
            " T1[\"r1\", \"c1\"] ",
            " T1[r1, c1] ",
            " T1['r1', 'c1'] ",
            "T1[\"r1\",\"c1\"]",
        ] {
            let (table, row, col) =
                parse_coordinate_tokens(input, None, None).expect("valid coordinate");
            assert_eq!(table.as_str(), "T1");
            assert_eq!(row.as_str(), "r1");
            assert_eq!(col.as_str(), "c1");
        }

        let (table, row, col) =
            parse_coordinate_tokens(r#"T1["row\", \"y", "col\", \"x"]"#, None, None)
                .expect("escaped canonical coordinate");
        assert_eq!(table.as_str(), "T1");
        assert_eq!(row.as_str(), r#"row", "y"#);
        assert_eq!(col.as_str(), r#"col", "x"#);

        let (table, row, col) =
            parse_coordinate_tokens("T1['a, b', 'c d']", None, None).expect("single-quoted comma");
        assert_eq!(table.as_str(), "T1");
        assert_eq!(row.as_str(), "a, b");
        assert_eq!(col.as_str(), "c d");

        let (table, row, col) = parse_coordinate_tokens("T1['España', '東京']", None, None)
            .expect("single-quoted unicode");
        assert_eq!(table.as_str(), "T1");
        assert_eq!(row.as_str(), "España");
        assert_eq!(col.as_str(), "東京");
    }

    #[test]
    fn test_inspect_table_cells_roundtrip_with_comma_quote_in_row_id() {
        use crate::compiler::Compiler;
        use crate::model::manifest::ProjectManifest;
        use crate::model::table::TableSpec;

        let manifest: ProjectManifest = serde_json::from_value(serde_json::json!({
            "model_name": "Test",
            "sheets": [{ "name": "S1", "bands": [{ "lanes": [{ "tables": ["T1"] }] }] }]
        }))
        .unwrap();
        let table: TableSpec = serde_json::from_value(serde_json::json!({
            "id": "T1",
            "title": "Table 1",
            "columns": [
                { "kind": "data", "id": "col\", \"x", "role": "measure" },
                { "kind": "data", "id": "c", "role": "measure" },
                { "kind": "data", "id": "b\", \"c", "role": "measure" }
            ],
            "rows": [
                {
                    "kind": "data",
                    "id": "row\", \"y",
                    "cells": {
                        "col\", \"x": 42.0,
                        "c": 1.0,
                        "b\", \"c": 2.0
                    }
                },
                {
                    "kind": "data",
                    "id": "a\", \"b",
                    "cells": {
                        "col\", \"x": 3.0,
                        "c": 10.0,
                        "b\", \"c": 20.0
                    }
                },
                {
                    "kind": "data",
                    "id": "a",
                    "cells": {
                        "col\", \"x": 4.0,
                        "c": 30.0,
                        "b\", \"c": 40.0
                    }
                }
            ]
        }))
        .unwrap();

        let compiled = Compiler::compile(&manifest, &[table]).unwrap();
        let insp = compiled.inspect_table(&TableId::from("T1")).unwrap();
        let expected_id = CellId::new("T1", "row\", \"y", "col\", \"x");
        assert_eq!(expected_id.to_string(), r#"T1["row\", \"y", "col\", \"x"]"#);
        assert_eq!(
            compiled
                .parse_coordinate(&expected_id.to_string(), None, None)
                .unwrap(),
            expected_id
        );
        assert_eq!(
            compiled
                .parse_coordinate("T1", Some("row\", \"y"), Some("col\", \"x"))
                .unwrap(),
            expected_id
        );
        let cell_info = insp.cells.get(&expected_id).unwrap();
        assert_eq!(cell_info.row.as_str(), "row\", \"y");
        assert_eq!(cell_info.col.as_str(), "col\", \"x");

        let json_str = serde_json::to_string(&insp).unwrap();
        let roundtripped: TableInspection = serde_json::from_str(&json_str).unwrap();
        assert_eq!(roundtripped, insp);
        assert_eq!(
            roundtripped
                .cells
                .get(&CellId::new("T1", "a\", \"b", "c"))
                .unwrap()
                .value,
            CellValue::Number(10.0)
        );
        assert_eq!(
            roundtripped
                .cells
                .get(&CellId::new("T1", "a", "b\", \"c"))
                .unwrap()
                .value,
            CellValue::Number(40.0)
        );
    }
}
