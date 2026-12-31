//! Compilation engine and sequential pass orchestration.
//!
//! Orchestrates the multi-pass compilation pipeline transforming high-level
//! model specifications into evaluated models and compiled `.xlsx` workbooks.

pub mod compiled;
pub mod emission;
pub mod error;
pub mod eval;
pub mod graph;
pub mod ir;
pub mod layout;
pub mod lowering;

pub use compiled::{
    ActionSyntax, CellError, CellInspection, CellNeighborInspection, CheckItem, CheckOptions,
    CheckReport, CheckStatus, ColumnInspection, CompiledModel, DependencyNode,
    DependencyTraceFormat, DependencyTraceOptions, DependencyTree, DependencyTruncation,
    Diagnostic, DiagnosticCode, DiagnosticFilter, DiagnosticSeverity, FORMULA_COMPLEXITY_MAX_REFS,
    FORMULA_COMPLEXITY_MAX_UTF16, InspectionError, MAX_CHECK_TARGETS, ModelMarkdownDetail,
    ModelMarkdownOptions, ModelSummary, NextAction, RecomputedModel, RowInspection,
    RuntimeErrorOrigin, SheetCellInspection, SheetCellKind, SheetInspection, SheetRowInspection,
    SheetSummary, TableCellInfo, TableInspection, TableSummary, parse_coordinate_tokens,
};
pub use emission::{
    CellFormatKey, EmissionError, EmissionOptions, FormatCache, SpanEdge, WorkbookEmitter,
};
pub use error::{CompilerError, ErrorDiagnostic};
pub use eval::{EvalError, EvaluatedModel, Evaluator, eval_expr, validate_conditional_formats};
pub use layout::{
    LayoutError, LayoutMap, LayoutPlanner, PhysicalCoordinate, PrintArea, SheetLayout,
    SheetPrintLayout, StyleRole, TablePlacement, col_to_excel_col,
};
pub use lowering::{FormulaLowerer, LoweredFormulaMap, LoweringError, MAX_EXCEL_FORMULA_UTF16};

use crate::functions::registry::FunctionRegistry;
use crate::model::manifest::ProjectManifest;
use crate::model::table::{TableSpec, validate_tables};
use crate::model::theme::Theme;

fn validate_workbook_specs(
    manifest: &ProjectManifest,
    tables: &[TableSpec],
) -> Result<Theme, CompilerError> {
    manifest.validate()?;
    let theme = manifest.resolve_theme()?;
    manifest.validate_print_with_theme(&theme)?;
    validate_tables(tables)?;
    manifest.validate_with_tables(tables)?;
    Ok(theme)
}

/// High-level compiler driver orchestrating compilation passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Compiler;

impl Compiler {
    /// Compiles and topologically evaluates a model specification into an in-memory evaluated model.
    ///
    /// Uses the default standard Excel function registry.
    ///
    /// # Errors
    /// Returns [`CompilerError`] if specification validation fails (Pass 1), grid expansion fails (Pass 2),
    /// circular dependencies or unresolved references are detected (Pass 3), or runtime evaluation encounters
    /// an internal compiler failure (Pass 4).
    pub fn evaluate(
        manifest: &ProjectManifest,
        tables: &[TableSpec],
    ) -> Result<EvaluatedModel, CompilerError> {
        Self::evaluate_with_registry(manifest, tables, FunctionRegistry::standard_ref())
    }

    /// Compiles and topologically evaluates a model specification using a custom function registry.
    ///
    /// # Errors
    /// Returns [`CompilerError`] if any compilation pass encounters an error.
    pub fn evaluate_with_registry(
        manifest: &ProjectManifest,
        tables: &[TableSpec],
        registry: &FunctionRegistry,
    ) -> Result<EvaluatedModel, CompilerError> {
        validate_workbook_specs(manifest, tables)?;

        let (symbol_table, grid) = ir::expand::expand_validated_workbook(manifest, tables)?;
        let graph = graph::DependencyGraph::from_grid(&grid, &symbol_table)?;
        let evaluated_model = eval::Evaluator::evaluate(&grid, &graph, &symbol_table, registry)?;
        eval::validate_conditional_formats(manifest, tables, &grid, evaluated_model.cell_types())?;

        Ok(evaluated_model)
    }

    /// Plans the 2D spatial layout for a workbook model (Pass 5).
    ///
    /// # Errors
    /// Returns [`CompilerError`] if specification validation, theme resolution, IR expansion, or spatial layout planning encounters an error.
    pub fn plan_layout(
        manifest: &ProjectManifest,
        tables: &[TableSpec],
        evaluated: Option<&EvaluatedModel>,
    ) -> Result<LayoutMap, CompilerError> {
        let theme = validate_workbook_specs(manifest, tables)?;

        let (_symbol_table, grid) = ir::expand::expand_validated_workbook(manifest, tables)?;
        let layout_map =
            layout::LayoutPlanner::plan_validated(manifest, tables, &grid, &theme, evaluated)?;
        Ok(layout_map)
    }

    /// Lowers all formula expressions across the workbook into concrete Excel formula strings (Pass 6a).
    ///
    /// # Errors
    /// Returns [`CompilerError`] if specification validation, IR expansion, or formula lowering encounters an error.
    pub fn lower_formulas(
        manifest: &ProjectManifest,
        tables: &[TableSpec],
        layout_map: &LayoutMap,
    ) -> Result<LoweredFormulaMap, CompilerError> {
        validate_workbook_specs(manifest, tables)?;

        let (symbol_table, grid) = ir::expand::expand_validated_workbook(manifest, tables)?;
        let lowered_map = lowering::FormulaLowerer::lower_grid(&grid, &symbol_table, layout_map)?;
        Ok(lowered_map)
    }

    /// Compiles a complete model specification through Passes 1–6a into a [`CompiledModel`].
    ///
    /// Uses the default standard Excel function registry.
    ///
    /// # Errors
    /// Returns [`CompilerError`] if specification validation, theme resolution, IR expansion, dependency graph construction,
    /// in-memory topological calculation, 2D layout planning, or formula lowering fails.
    pub fn compile(
        manifest: &ProjectManifest,
        tables: &[TableSpec],
    ) -> Result<CompiledModel, CompilerError> {
        Self::compile_with_registry(manifest, tables, FunctionRegistry::standard_ref())
    }

    /// Compiles a complete model specification through Passes 1–6a using a custom function registry.
    ///
    /// # Errors
    /// Returns [`CompilerError`] if any compilation pass encounters an error.
    pub fn compile_with_registry(
        manifest: &ProjectManifest,
        tables: &[TableSpec],
        registry: &FunctionRegistry,
    ) -> Result<CompiledModel, CompilerError> {
        let theme = validate_workbook_specs(manifest, tables)?;

        let (symbol_table, grid) = ir::expand::expand_validated_workbook(manifest, tables)?;
        let graph = graph::DependencyGraph::from_grid(&grid, &symbol_table)?;
        let evaluated = eval::Evaluator::evaluate(&grid, &graph, &symbol_table, registry)?;
        eval::validate_conditional_formats(manifest, tables, &grid, evaluated.cell_types())?;
        let layout_map = layout::LayoutPlanner::plan_validated(
            manifest,
            tables,
            &grid,
            &theme,
            Some(&evaluated),
        )?;
        let lowered_map = lowering::FormulaLowerer::lower_grid(&grid, &symbol_table, &layout_map)?;

        let mut tables_map = indexmap::IndexMap::with_capacity(tables.len());
        for sheet in &manifest.sheets {
            for table_id in sheet.table_ids() {
                if let Some(table) = tables.iter().find(|t| t.id == *table_id) {
                    tables_map.insert(table.id.clone(), table.clone());
                }
            }
        }

        Ok(CompiledModel {
            manifest: manifest.clone(),
            tables: tables_map,
            theme,
            symbol_table,
            grid,
            graph,
            evaluated,
            layout_map,
            lowered_map,
            custom_registry: compiled::snapshot_registry(registry, None),
        })
    }

    /// Compiles a model specification into an in-memory `.xlsx` workbook byte buffer.
    ///
    /// # Errors
    /// Returns [`CompilerError`] if specification validation, theme resolution, IR expansion, spatial layout,
    /// formula lowering, or binary emission fails.
    pub fn emit_workbook(
        manifest: &ProjectManifest,
        tables: &[TableSpec],
        options: &EmissionOptions,
    ) -> Result<Vec<u8>, CompilerError> {
        let compiled = Self::compile(manifest, tables)?;
        compiled.emit_workbook(options)
    }
}
