//! Pure on-demand diagnostic engine, AST error-origin tracer, and bounded health triage.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use crate::compiler::compiled::CompiledModel;
use crate::compiler::compiled::error::InspectionError;
use crate::compiler::compiled::layout_metrics::{
    PrintFitMetrics, build_sheet_geometry, collect_grid_measure_text_inflations,
    collect_header_group_clips, collect_subtitle_overflows, collect_wrap_counts,
    compute_sheet_print_metrics,
};
use crate::compiler::compiled::model::CellError;
use crate::compiler::eval::ValueLookup;
use crate::compiler::eval::expr::eval_expr_validated;
use crate::compiler::graph::{collect_references, resolve_table_ref};
use crate::compiler::ir::cell::CellPayload;
use crate::compiler::ir::id::CellId;
use crate::compiler::ir::symbol::SymbolTable;
use crate::compiler::layout::col_to_excel_col;
use crate::compiler::lowering::address::format_sheet_address;
use crate::expr::ast::{BinaryOp, CallArg, Expr, Literal, UnaryOp};
use crate::functions::FunctionRegistry;
use crate::functions::lookup::search::{MatchMode, SearchMode, find_match_index};
use crate::model::id::{ColId, RowId, SheetId, TableId};
use crate::model::table::{
    CellInput, ColumnSpec, DataColumnSpec, DataRowSpec, RowSpec, TableSpec, ValueLiteral,
};
use crate::value::{CellValue, ExcelError, f64_to_strict_integer};

/// Maximum number of affected target strings included per [`CheckItem`].
pub const MAX_CHECK_TARGETS: usize = 5;

/// Maximum syntactic AST `Expr::Reference` count before `FORMULA_COMPLEXITY` fires.
pub const FORMULA_COMPLEXITY_MAX_REFS: usize = 20;

/// Maximum lowered Excel formula body length (excluding leading `=`, in UTF-16 code units)
/// before `FORMULA_COMPLEXITY` fires.
pub const FORMULA_COMPLEXITY_MAX_UTF16: usize = 500;

/// Canonical diagnostic rule codes emitted by `CompiledModel::diagnostics` and `check`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DiagnosticCode {
    RuntimeError,
    PrintLowScale,
    PrintPageOverflow,
    SubtitleOverflow,
    HeaderClip,
    GridMeasureTextInflation,
    FormulaComplexity,
    VectorLiteralOverride,
    UnreferencedInput,
}

impl DiagnosticCode {
    /// All Increment 1 diagnostic codes in canonical discriminant order.
    pub const ALL: [Self; 9] = [
        Self::RuntimeError,
        Self::PrintLowScale,
        Self::PrintPageOverflow,
        Self::SubtitleOverflow,
        Self::HeaderClip,
        Self::GridMeasureTextInflation,
        Self::FormulaComplexity,
        Self::VectorLiteralOverride,
        Self::UnreferencedInput,
    ];

    /// Canonical `SCREAMING_SNAKE_CASE` wire code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RuntimeError => "RUNTIME_ERROR",
            Self::PrintLowScale => "PRINT_LOW_SCALE",
            Self::PrintPageOverflow => "PRINT_PAGE_OVERFLOW",
            Self::SubtitleOverflow => "SUBTITLE_OVERFLOW",
            Self::HeaderClip => "HEADER_CLIP",
            Self::GridMeasureTextInflation => "GRID_MEASURE_TEXT_INFLATION",
            Self::FormulaComplexity => "FORMULA_COMPLEXITY",
            Self::VectorLiteralOverride => "VECTOR_LITERAL_OVERRIDE",
            Self::UnreferencedInput => "UNREFERENCED_INPUT",
        }
    }

    const fn rust_variant_name(self) -> &'static str {
        match self {
            Self::RuntimeError => "DiagnosticCode::RuntimeError",
            Self::PrintLowScale => "DiagnosticCode::PrintLowScale",
            Self::PrintPageOverflow => "DiagnosticCode::PrintPageOverflow",
            Self::SubtitleOverflow => "DiagnosticCode::SubtitleOverflow",
            Self::HeaderClip => "DiagnosticCode::HeaderClip",
            Self::GridMeasureTextInflation => "DiagnosticCode::GridMeasureTextInflation",
            Self::FormulaComplexity => "DiagnosticCode::FormulaComplexity",
            Self::VectorLiteralOverride => "DiagnosticCode::VectorLiteralOverride",
            Self::UnreferencedInput => "DiagnosticCode::UnreferencedInput",
        }
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Severity level for a diagnostic record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

impl DiagnosticSeverity {
    /// Canonical `snake_case` wire severity string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }

    const fn rust_variant_name(self) -> &'static str {
        match self {
            Self::Error => "DiagnosticSeverity::Error",
            Self::Warning => "DiagnosticSeverity::Warning",
        }
    }
}

impl fmt::Display for DiagnosticSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Origin classification for a runtime Excel error cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeErrorOrigin {
    Root,
    Propagated,
}

impl RuntimeErrorOrigin {
    /// Canonical `snake_case` wire origin string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Propagated => "propagated",
        }
    }
}

impl fmt::Display for RuntimeErrorOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Overall health status summary for a [`CheckReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Clean,
    Warnings,
    Errors,
}

impl CheckStatus {
    /// Canonical `snake_case` wire status string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Warnings => "warnings",
            Self::Errors => "errors",
        }
    }
}

impl fmt::Display for CheckStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Target language syntax for rendering [`CheckReport::to_markdown`] next-action snippets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionSyntax {
    Rust,
    Python,
    TypeScript,
}

/// Structured drill-down query recommendation attached to a [`CheckItem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NextAction {
    Diagnostics {
        codes: Vec<DiagnosticCode>,
        #[serde(default)]
        severity: Option<DiagnosticSeverity>,
        #[serde(default)]
        roots_only: bool,
        #[serde(default)]
        sheets: Vec<SheetId>,
        #[serde(default)]
        tables: Vec<TableId>,
    },
    Layout {
        #[serde(default)]
        sheets: Vec<SheetId>,
    },
    UnreferencedInputs {
        #[serde(default)]
        tables: Vec<TableId>,
    },
}

fn serialize_opt_excel_error_code<S>(
    err: &Option<ExcelError>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match err {
        Some(e) => serializer.serialize_str(e.as_str()),
        None => serializer.serialize_none(),
    }
}

fn deserialize_opt_excel_error_code<'de, D>(deserializer: D) -> Result<Option<ExcelError>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    match opt {
        None => Ok(None),
        Some(code) => ExcelError::from_code(&code)
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom(format!("Unknown Excel error code '{code}'"))),
    }
}

/// Structured diagnostic finding emitted by `CompiledModel::diagnostics` and `RecomputedModel::diagnostics`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    #[serde(default)]
    pub origin: Option<RuntimeErrorOrigin>,
    #[serde(
        default,
        serialize_with = "serialize_opt_excel_error_code",
        deserialize_with = "deserialize_opt_excel_error_code"
    )]
    pub excel_error: Option<ExcelError>,
    #[serde(default)]
    pub is_explicit_na: Option<bool>,
    #[serde(default)]
    pub sheet: Option<SheetId>,
    #[serde(default)]
    pub table: Option<TableId>,
    #[serde(default)]
    pub coordinate: Option<CellId>,
    #[serde(default)]
    pub physical_address: Option<String>,
    #[serde(default)]
    pub root_causes: Vec<CellId>,
    pub message: String,
}

/// Grouped bounded triage item within a [`CheckReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckItem {
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub count: usize,
    #[serde(default)]
    pub root_count: Option<usize>,
    pub affected_targets: Vec<String>,
    pub truncated_count: usize,
    pub next_action: NextAction,
}

/// Bounded workbook health-check report returned by `CompiledModel::check` and `RecomputedModel::check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    pub status: CheckStatus,
    pub error_count: usize,
    pub root_error_count: usize,
    pub warning_count: usize,
    pub items: Vec<CheckItem>,
}

impl CheckReport {
    /// Renders a concise, deterministic Markdown triage summary with language-adapted drill-down snippets.
    ///
    /// Layout (`to_markdown("layout")`) and `unreferenced_inputs` snippets target the base `CompiledModel`,
    /// even when the report was produced by `RecomputedModel::check`.
    #[must_use]
    pub fn to_markdown(&self, syntax: ActionSyntax) -> String {
        let mut lines = Vec::with_capacity(self.items.len() + 3);
        let header = if self.error_count > 0 {
            format!(
                "Status: {} | Errors: {} ({} roots) | Warnings: {}",
                self.status, self.error_count, self.root_error_count, self.warning_count
            )
        } else {
            format!(
                "Status: {} | Errors: 0 | Warnings: {}",
                self.status, self.warning_count
            )
        };
        lines.push(header);

        if !self.items.is_empty() {
            lines.push(String::new());
            for item in &self.items {
                let count_label = match item.root_count {
                    Some(1) => format!("{} (1 root)", item.count),
                    Some(roots) => format!("{} ({roots} roots)", item.count),
                    None => item.count.to_string(),
                };
                let mut target_text = item
                    .affected_targets
                    .iter()
                    .map(|t| format!("`{t}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                if item.truncated_count > 0 {
                    if !target_text.is_empty() {
                        target_text.push(' ');
                    }
                    target_text.push_str(&format!("(+{} more)", item.truncated_count));
                }
                let action_snippet = format_next_action(&item.next_action, syntax);
                lines.push(format!(
                    "- [{}] `{}` x{count_label}: {target_text} | next: `{action_snippet}`",
                    item.severity, item.code
                ));
            }
        }

        let mut out = lines.join("\n");
        out.push('\n');
        out
    }
}

/// Configuration options for [`CompiledModel::check`] and [`RecomputedModel::check`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CheckOptions {
    pub input_tables: Option<Vec<TableId>>,
}

/// Structured filter options for [`CompiledModel::diagnostics`] and [`RecomputedModel::diagnostics`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiagnosticFilter {
    pub codes: Option<Vec<DiagnosticCode>>,
    pub severity: Option<DiagnosticSeverity>,
    pub sheets: Option<Vec<SheetId>>,
    pub tables: Option<Vec<TableId>>,
    pub roots_only: bool,
    pub input_tables: Option<Vec<TableId>>,
}

fn quote_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn format_string_list(items: &[String]) -> String {
    format!(
        "[{}]",
        items
            .iter()
            .map(|s| quote_string(s))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn format_next_action(action: &NextAction, syntax: ActionSyntax) -> String {
    match (action, syntax) {
        (
            NextAction::Diagnostics {
                codes,
                severity,
                roots_only,
                sheets,
                tables,
            },
            ActionSyntax::Python,
        ) => {
            let mut args = Vec::new();
            if !codes.is_empty() {
                let list: Vec<String> = codes.iter().map(|c| c.as_str().to_string()).collect();
                args.push(format!("codes={}", format_string_list(&list)));
            }
            if let Some(sev) = severity {
                args.push(format!("severity={}", quote_string(sev.as_str())));
            }
            if *roots_only {
                args.push("roots_only=True".to_string());
            }
            if !sheets.is_empty() {
                let list: Vec<String> = sheets.iter().map(ToString::to_string).collect();
                args.push(format!("sheets={}", format_string_list(&list)));
            }
            if !tables.is_empty() {
                let list: Vec<String> = tables.iter().map(ToString::to_string).collect();
                args.push(format!("tables={}", format_string_list(&list)));
            }
            format!("model.diagnostics({})", args.join(", "))
        }
        (NextAction::Layout { sheets }, ActionSyntax::Python) => {
            if sheets.is_empty() {
                "model.to_markdown(\"layout\")".to_string()
            } else {
                let list: Vec<String> = sheets.iter().map(ToString::to_string).collect();
                format!(
                    "model.to_markdown(\"layout\", sheets={})",
                    format_string_list(&list)
                )
            }
        }
        (NextAction::UnreferencedInputs { tables }, ActionSyntax::Python) => {
            if tables.is_empty() {
                "model.unreferenced_inputs()".to_string()
            } else {
                let list: Vec<String> = tables.iter().map(ToString::to_string).collect();
                format!(
                    "model.unreferenced_inputs(tables={})",
                    format_string_list(&list)
                )
            }
        }
        (
            NextAction::Diagnostics {
                codes,
                severity,
                roots_only,
                sheets,
                tables,
            },
            ActionSyntax::TypeScript,
        ) => {
            let mut fields = Vec::new();
            if !codes.is_empty() {
                let list: Vec<String> = codes.iter().map(|c| c.as_str().to_string()).collect();
                fields.push(format!("codes: {}", format_string_list(&list)));
            }
            if let Some(sev) = severity {
                fields.push(format!("severity: {}", quote_string(sev.as_str())));
            }
            if *roots_only {
                fields.push("rootsOnly: true".to_string());
            }
            if !sheets.is_empty() {
                let list: Vec<String> = sheets.iter().map(ToString::to_string).collect();
                fields.push(format!("sheets: {}", format_string_list(&list)));
            }
            if !tables.is_empty() {
                let list: Vec<String> = tables.iter().map(ToString::to_string).collect();
                fields.push(format!("tables: {}", format_string_list(&list)));
            }
            if fields.is_empty() {
                "model.diagnostics()".to_string()
            } else {
                format!("model.diagnostics({{ {} }})", fields.join(", "))
            }
        }
        (NextAction::Layout { sheets }, ActionSyntax::TypeScript) => {
            if sheets.is_empty() {
                "model.toMarkdown(\"layout\")".to_string()
            } else {
                let list: Vec<String> = sheets.iter().map(ToString::to_string).collect();
                format!(
                    "model.toMarkdown(\"layout\", {{ sheets: {} }})",
                    format_string_list(&list)
                )
            }
        }
        (NextAction::UnreferencedInputs { tables }, ActionSyntax::TypeScript) => {
            if tables.is_empty() {
                "model.unreferencedInputs()".to_string()
            } else {
                let list: Vec<String> = tables.iter().map(ToString::to_string).collect();
                format!(
                    "model.unreferencedInputs({{ tables: {} }})",
                    format_string_list(&list)
                )
            }
        }
        (
            NextAction::Diagnostics {
                codes,
                severity,
                roots_only,
                sheets,
                tables,
            },
            ActionSyntax::Rust,
        ) => {
            let mut fields = Vec::new();
            if !codes.is_empty() {
                let list = codes
                    .iter()
                    .map(|c| c.rust_variant_name())
                    .collect::<Vec<_>>()
                    .join(", ");
                fields.push(format!("codes: Some(vec![{list}])"));
            }
            if let Some(sev) = severity {
                fields.push(format!("severity: Some({})", sev.rust_variant_name()));
            }
            if *roots_only {
                fields.push("roots_only: true".to_string());
            }
            if !sheets.is_empty() {
                let list = sheets
                    .iter()
                    .map(|s| format!("SheetId::from({})", quote_string(s.as_str())))
                    .collect::<Vec<_>>()
                    .join(", ");
                fields.push(format!("sheets: Some(vec![{list}])"));
            }
            if !tables.is_empty() {
                let list = tables
                    .iter()
                    .map(|t| format!("TableId::from({})", quote_string(t.as_str())))
                    .collect::<Vec<_>>()
                    .join(", ");
                fields.push(format!("tables: Some(vec![{list}])"));
            }
            if fields.is_empty() {
                "model.diagnostics(&DiagnosticFilter::default())".to_string()
            } else {
                format!(
                    "model.diagnostics(&DiagnosticFilter {{ {}, ..Default::default() }})",
                    fields.join(", ")
                )
            }
        }
        (NextAction::Layout { sheets }, ActionSyntax::Rust) => {
            if sheets.is_empty() {
                "model.to_markdown(&ModelMarkdownOptions { detail: ModelMarkdownDetail::Layout, ..Default::default() })".to_string()
            } else {
                let list = sheets
                    .iter()
                    .map(|s| format!("SheetId::from({})", quote_string(s.as_str())))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "model.to_markdown(&ModelMarkdownOptions {{ detail: ModelMarkdownDetail::Layout, sheets: Some(vec![{list}]), ..Default::default() }})"
                )
            }
        }
        (NextAction::UnreferencedInputs { tables }, ActionSyntax::Rust) => {
            if tables.is_empty() {
                "model.unreferenced_inputs(None, None)".to_string()
            } else {
                let list = tables
                    .iter()
                    .map(|t| format!("TableId::from({})", quote_string(t.as_str())))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("model.unreferenced_inputs(None, Some(&[{list}]))")
            }
        }
    }
}

/// Precomputed canonical ordering indices (`sheet -> band -> lane -> table -> row -> col`).
struct CanonicalOrder<'a> {
    sheet_idx: IndexMap<&'a str, usize>,
    table_pos: IndexMap<&'a TableId, (usize, usize)>,
    row_idx: IndexMap<&'a TableId, IndexMap<&'a RowId, usize>>,
    col_idx: IndexMap<&'a TableId, IndexMap<&'a ColId, usize>>,
}

impl<'a> CanonicalOrder<'a> {
    fn new(model: &'a CompiledModel) -> Self {
        let mut sheet_idx = IndexMap::with_capacity(model.manifest.sheets.len());
        let mut table_pos = IndexMap::with_capacity(model.tables.len());
        let mut row_idx = IndexMap::with_capacity(model.tables.len());
        let mut col_idx = IndexMap::with_capacity(model.tables.len());

        let mut next_table_idx = 0usize;
        for (s_idx, sheet_spec) in model.manifest.sheets.iter().enumerate() {
            sheet_idx.insert(sheet_spec.name.as_str(), s_idx);
            for tid in sheet_spec.table_ids() {
                let Some((table_key, table_spec)) = model.tables.get_key_value(tid) else {
                    continue;
                };
                table_pos.insert(table_key, (s_idx, next_table_idx));
                next_table_idx += 1;

                let mut r_map = IndexMap::new();
                for (r_i, row) in table_spec.rows.iter().enumerate() {
                    if let RowSpec::Data(d) = row {
                        r_map.insert(&d.id, r_i);
                    }
                }
                let mut c_map = IndexMap::new();
                for (c_i, col) in table_spec.columns.iter().enumerate() {
                    if let ColumnSpec::Data(d) = col {
                        c_map.insert(&d.id, c_i);
                    }
                }
                row_idx.insert(table_key, r_map);
                col_idx.insert(table_key, c_map);
            }
        }

        Self {
            sheet_idx,
            table_pos,
            row_idx,
            col_idx,
        }
    }

    fn cell_key(&self, cell: &CellId) -> (usize, usize, usize, usize) {
        let (s_idx, t_idx) = self
            .table_pos
            .get(&cell.table)
            .copied()
            .unwrap_or((usize::MAX, usize::MAX));
        let r_idx = self
            .row_idx
            .get(&cell.table)
            .and_then(|m| m.get(&cell.row).copied())
            .unwrap_or(usize::MAX);
        let c_idx = self
            .col_idx
            .get(&cell.table)
            .and_then(|m| m.get(&cell.col).copied())
            .unwrap_or(usize::MAX);
        (s_idx, t_idx, r_idx, c_idx)
    }

    fn diagnostic_key(&self, d: &Diagnostic) -> DiagnosticSortKey {
        let propagated_rank = match d.origin {
            Some(RuntimeErrorOrigin::Propagated) => 1u8,
            Some(RuntimeErrorOrigin::Root) | None => 0u8,
        };
        let sheet_idx = d
            .sheet
            .as_ref()
            .and_then(|s| self.sheet_idx.get(s.as_str()).copied())
            .unwrap_or(usize::MAX);
        let table_idx = d
            .table
            .as_ref()
            .and_then(|t| self.table_pos.get(t).map(|&(_, ti)| ti));
        let cell_rc = d.coordinate.as_ref().map(|c| {
            let (_, _, r, col) = self.cell_key(c);
            (r, col)
        });
        DiagnosticSortKey {
            severity: d.severity,
            propagated_rank,
            sheet_idx,
            table_idx,
            cell_rc,
            code: d.code,
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct DiagnosticSortKey {
    severity: DiagnosticSeverity,
    propagated_rank: u8,
    sheet_idx: usize,
    table_idx: Option<usize>,
    cell_rc: Option<(usize, usize)>,
    code: DiagnosticCode,
}

// ---------------------------------------------------------------------------
// AST Error-Origin Tracer
// ---------------------------------------------------------------------------

enum TraceOutcome {
    Value(CellValue),
    /// Returned only for an unknown custom function (registered via `compile_with_registry`)
    /// whose eager arguments contained no errors.
    Unknown,
}

struct TraceResult {
    outcome: TraceOutcome,
    direct_cell_causes: Vec<CellId>,
    is_explicit_na: bool,
}

impl TraceResult {
    fn value(val: CellValue) -> Self {
        Self {
            outcome: TraceOutcome::Value(val),
            direct_cell_causes: Vec::new(),
            is_explicit_na: false,
        }
    }

    fn local_error(err: ExcelError) -> Self {
        Self {
            outcome: TraceOutcome::Value(CellValue::Error(err)),
            direct_cell_causes: Vec::new(),
            is_explicit_na: false,
        }
    }

    fn propagated_error(err: ExcelError, causes: Vec<CellId>) -> Self {
        Self {
            outcome: TraceOutcome::Value(CellValue::Error(err)),
            direct_cell_causes: causes,
            is_explicit_na: false,
        }
    }

    fn as_error(&self) -> Option<ExcelError> {
        match &self.outcome {
            TraceOutcome::Value(CellValue::Error(e)) => Some(*e),
            TraceOutcome::Value(
                CellValue::Number(_)
                | CellValue::Text(_)
                | CellValue::Boolean(_)
                | CellValue::Empty,
            )
            | TraceOutcome::Unknown => None,
        }
    }
}

fn eval_literal_ast(lit: &Literal) -> CellValue {
    match lit {
        Literal::Number(n) => CellValue::number(*n),
        Literal::String(s) => CellValue::Text(s.clone()),
        Literal::Boolean(b) => CellValue::Boolean(*b),
    }
}

fn trace_expr(
    expr: &Expr,
    origin: &CellId,
    values: ValueLookup<'_>,
    symbol_table: &SymbolTable,
) -> TraceResult {
    match expr {
        Expr::Literal(lit) => TraceResult::value(eval_literal_ast(lit)),

        Expr::Reference(table_ref) => {
            let Ok(slice) = resolve_table_ref(origin, table_ref, symbol_table) else {
                return TraceResult::local_error(ExcelError::Ref);
            };
            let Some(target) = slice.cells.first() else {
                return TraceResult::local_error(ExcelError::Ref);
            };
            let val = values.get(target).cloned().unwrap_or(CellValue::Empty);
            match val {
                CellValue::Error(err) => TraceResult::propagated_error(err, vec![target.clone()]),
                other @ (CellValue::Number(_)
                | CellValue::Text(_)
                | CellValue::Boolean(_)
                | CellValue::Empty) => TraceResult::value(other),
            }
        }

        Expr::Unary {
            op,
            expr: inner_expr,
        } => {
            let inner = trace_expr(inner_expr, origin, values, symbol_table);
            if let Some(err) = inner.as_error() {
                return TraceResult::propagated_error(err, inner.direct_cell_causes);
            }
            match inner.outcome {
                TraceOutcome::Unknown => TraceResult {
                    outcome: TraceOutcome::Unknown,
                    direct_cell_causes: Vec::new(),
                    is_explicit_na: false,
                },
                TraceOutcome::Value(val) => match val.strict_number() {
                    Ok(n) => match op {
                        UnaryOp::Neg => TraceResult::value(CellValue::number(-n)),
                    },
                    Err(err) => TraceResult::local_error(err),
                },
            }
        }

        Expr::Binary { op, left, right } => {
            let lhs = trace_expr(left, origin, values, symbol_table);
            let rhs = trace_expr(right, origin, values, symbol_table);

            match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Pow => {
                    if let Some(err) = lhs.as_error() {
                        return TraceResult::propagated_error(err, lhs.direct_cell_causes);
                    }
                    let lhs_num = match &lhs.outcome {
                        TraceOutcome::Value(v) => match v.strict_number() {
                            Ok(n) => Some(n),
                            Err(err) => return TraceResult::local_error(err),
                        },
                        TraceOutcome::Unknown => None,
                    };

                    if let Some(err) = rhs.as_error() {
                        return TraceResult::propagated_error(err, rhs.direct_cell_causes);
                    }
                    let rhs_num = match &rhs.outcome {
                        TraceOutcome::Value(v) => match v.strict_number() {
                            Ok(n) => Some(n),
                            Err(err) => return TraceResult::local_error(err),
                        },
                        TraceOutcome::Unknown => None,
                    };

                    let (Some(a), Some(b)) = (lhs_num, rhs_num) else {
                        return TraceResult {
                            outcome: TraceOutcome::Unknown,
                            direct_cell_causes: Vec::new(),
                            is_explicit_na: false,
                        };
                    };

                    let computed = match op {
                        BinaryOp::Add => CellValue::number(a + b),
                        BinaryOp::Sub => CellValue::number(a - b),
                        BinaryOp::Mul => CellValue::number(a * b),
                        BinaryOp::Div => {
                            if b == 0.0 {
                                CellValue::Error(ExcelError::Div0)
                            } else {
                                CellValue::number(a / b)
                            }
                        }
                        BinaryOp::Pow => {
                            if a == 0.0 && b == 0.0 {
                                CellValue::Error(ExcelError::Num)
                            } else if a == 0.0 && b < 0.0 {
                                CellValue::Error(ExcelError::Div0)
                            } else if a < 0.0 && b.fract() != 0.0 {
                                CellValue::Error(ExcelError::Num)
                            } else {
                                CellValue::number(a.powf(b))
                            }
                        }
                        BinaryOp::Eq
                        | BinaryOp::NotEq
                        | BinaryOp::Lt
                        | BinaryOp::Lte
                        | BinaryOp::Gt
                        | BinaryOp::Gte => unreachable!("comparison op in arithmetic arm"),
                    };
                    TraceResult::value(computed)
                }
                BinaryOp::Eq
                | BinaryOp::NotEq
                | BinaryOp::Lt
                | BinaryOp::Lte
                | BinaryOp::Gt
                | BinaryOp::Gte => {
                    if let Some(err) = lhs.as_error() {
                        return TraceResult::propagated_error(err, lhs.direct_cell_causes);
                    }
                    if let Some(err) = rhs.as_error() {
                        return TraceResult::propagated_error(err, rhs.direct_cell_causes);
                    }
                    let (TraceOutcome::Value(lv), TraceOutcome::Value(rv)) =
                        (&lhs.outcome, &rhs.outcome)
                    else {
                        return TraceResult {
                            outcome: TraceOutcome::Unknown,
                            direct_cell_causes: Vec::new(),
                            is_explicit_na: false,
                        };
                    };
                    let ord = match lv.compare_relational(rv) {
                        Ok(o) => o,
                        Err(err) => return TraceResult::local_error(err),
                    };
                    let b = match op {
                        BinaryOp::Eq => ord == Ordering::Equal,
                        BinaryOp::NotEq => ord != Ordering::Equal,
                        BinaryOp::Lt => ord == Ordering::Less,
                        BinaryOp::Lte => ord != Ordering::Greater,
                        BinaryOp::Gt => ord == Ordering::Greater,
                        BinaryOp::Gte => ord != Ordering::Less,
                        BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Pow => unreachable!("arithmetic op in comparison arm"),
                    };
                    TraceResult::value(CellValue::Boolean(b))
                }
            }
        }

        Expr::FunctionCall { name, args } => {
            trace_function_call(expr, name, args, origin, values, symbol_table)
        }
    }
}

fn trace_function_call(
    full_expr: &Expr,
    name: &str,
    args: &[CallArg],
    origin: &CellId,
    values: ValueLookup<'_>,
    symbol_table: &SymbolTable,
) -> TraceResult {
    let upper = name.to_ascii_uppercase();
    match upper.as_str() {
        "NA" => TraceResult {
            outcome: TraceOutcome::Value(CellValue::Error(ExcelError::Na)),
            direct_cell_causes: Vec::new(),
            is_explicit_na: true,
        },

        "ISERROR" => {
            let Some(CallArg::Expr(val_expr)) = args.first() else {
                return TraceResult::local_error(ExcelError::Value);
            };
            let res = trace_expr(val_expr, origin, values, symbol_table);
            match res.outcome {
                TraceOutcome::Value(v) => {
                    TraceResult::value(CellValue::Boolean(matches!(v, CellValue::Error(_))))
                }
                TraceOutcome::Unknown => TraceResult {
                    outcome: TraceOutcome::Unknown,
                    direct_cell_causes: Vec::new(),
                    is_explicit_na: false,
                },
            }
        }

        "IF" => {
            let Some(CallArg::Expr(cond_expr)) = args.first() else {
                return TraceResult::local_error(ExcelError::Value);
            };
            let cond = trace_expr(cond_expr, origin, values, symbol_table);
            if let Some(err) = cond.as_error() {
                return TraceResult::propagated_error(err, cond.direct_cell_causes);
            }
            let TraceOutcome::Value(cond_val) = cond.outcome else {
                return TraceResult {
                    outcome: TraceOutcome::Unknown,
                    direct_cell_causes: Vec::new(),
                    is_explicit_na: false,
                };
            };
            let branch_idx = match cond_val.strict_bool() {
                Ok(true) => 1,
                Ok(false) => 2,
                Err(err) => return TraceResult::local_error(err),
            };
            match args.get(branch_idx) {
                Some(CallArg::Expr(branch_expr)) => {
                    trace_expr(branch_expr, origin, values, symbol_table)
                }
                Some(CallArg::Omitted) | None => TraceResult::local_error(ExcelError::Value),
            }
        }

        "IFERROR" => {
            let Some(CallArg::Expr(val_expr)) = args.first() else {
                return TraceResult::local_error(ExcelError::Value);
            };
            let val = trace_expr(val_expr, origin, values, symbol_table);
            if val.as_error().is_some() {
                match args.get(1) {
                    Some(CallArg::Expr(fallback_expr)) => {
                        trace_expr(fallback_expr, origin, values, symbol_table)
                    }
                    Some(CallArg::Omitted) | None => TraceResult::local_error(ExcelError::Value),
                }
            } else {
                val
            }
        }

        "CHOOSE" => {
            let Some(CallArg::Expr(idx_expr)) = args.first() else {
                return TraceResult::local_error(ExcelError::Value);
            };
            let idx_res = trace_expr(idx_expr, origin, values, symbol_table);
            if let Some(err) = idx_res.as_error() {
                return TraceResult::propagated_error(err, idx_res.direct_cell_causes);
            }
            let TraceOutcome::Value(idx_val) = idx_res.outcome else {
                return TraceResult {
                    outcome: TraceOutcome::Unknown,
                    direct_cell_causes: Vec::new(),
                    is_explicit_na: false,
                };
            };
            let idx = match idx_val.strict_integer() {
                Ok(i) => i,
                Err(err) => return TraceResult::local_error(err),
            };
            if idx < 1 {
                return TraceResult::local_error(ExcelError::Value);
            }
            let Ok(arg_pos) = usize::try_from(idx) else {
                return TraceResult::local_error(ExcelError::Value);
            };
            match args.get(arg_pos) {
                Some(CallArg::Expr(choice_expr)) => {
                    trace_expr(choice_expr, origin, values, symbol_table)
                }
                Some(CallArg::Omitted) | None => TraceResult::local_error(ExcelError::Value),
            }
        }

        "COUNT" => {
            let registry = FunctionRegistry::standard_ref();
            match eval_expr_validated(full_expr, origin, values, symbol_table, registry) {
                Ok(v) => TraceResult::value(v),
                Err(_) => TraceResult::local_error(ExcelError::Value),
            }
        }

        "INDEX" => trace_index_call(args, origin, values, symbol_table),

        "XLOOKUP" => trace_xlookup_call(args, origin, values, symbol_table),

        "XMATCH" => trace_xmatch_call(args, origin, values, symbol_table),

        _ => trace_eager_call(full_expr, name, args, origin, values, symbol_table),
    }
}

fn trace_index_call(
    args: &[CallArg],
    origin: &CellId,
    values: ValueLookup<'_>,
    symbol_table: &SymbolTable,
) -> TraceResult {
    let Some(CallArg::Expr(Expr::Reference(array_ref))) = args.first() else {
        return TraceResult::local_error(ExcelError::Ref);
    };
    let Ok(slice) = resolve_table_ref(origin, array_ref, symbol_table) else {
        return TraceResult::local_error(ExcelError::Ref);
    };
    let Some(CallArg::Expr(row_expr)) = args.get(1) else {
        return TraceResult::local_error(ExcelError::Value);
    };
    let row_res = trace_expr(row_expr, origin, values, symbol_table);
    let col_res = match args.get(2) {
        Some(CallArg::Expr(col_expr)) => Some(trace_expr(col_expr, origin, values, symbol_table)),
        Some(CallArg::Omitted) | None => None,
    };

    if slice.rows == 0 || slice.cols == 0 || slice.cells.is_empty() {
        return TraceResult::local_error(ExcelError::Ref);
    }
    if let Some(err) = row_res.as_error() {
        return TraceResult::propagated_error(err, row_res.direct_cell_causes);
    }
    let TraceOutcome::Value(row_val) = row_res.outcome else {
        return TraceResult {
            outcome: TraceOutcome::Unknown,
            direct_cell_causes: Vec::new(),
            is_explicit_na: false,
        };
    };
    let row_f = match row_val.strict_number() {
        Ok(n) => n,
        Err(err) => return TraceResult::local_error(err),
    };

    let col_f_opt = if let Some(cr) = col_res {
        if let Some(err) = cr.as_error() {
            return TraceResult::propagated_error(err, cr.direct_cell_causes);
        }
        let TraceOutcome::Value(col_val) = cr.outcome else {
            return TraceResult {
                outcome: TraceOutcome::Unknown,
                direct_cell_causes: Vec::new(),
                is_explicit_na: false,
            };
        };
        match col_val.strict_number() {
            Ok(n) => Some(n),
            Err(err) => return TraceResult::local_error(err),
        }
    } else {
        None
    };

    let row_num = match f64_to_strict_integer(row_f) {
        Ok(r) => r,
        Err(err) => return TraceResult::local_error(err),
    };

    let (target_row, target_col) = if let Some(col_f) = col_f_opt {
        let col_num = match f64_to_strict_integer(col_f) {
            Ok(c) => c,
            Err(err) => return TraceResult::local_error(err),
        };
        (row_num, col_num)
    } else if slice.rows == 1 {
        (1, row_num)
    } else {
        (row_num, 1)
    };

    if target_row < 1
        || target_row > slice.rows as i64
        || target_col < 1
        || target_col > slice.cols as i64
    {
        return TraceResult::local_error(ExcelError::Ref);
    }

    let idx = (target_row - 1) as usize * slice.cols + (target_col - 1) as usize;
    let Some(target_cell) = slice.cells.get(idx) else {
        return TraceResult::local_error(ExcelError::Ref);
    };
    let val = values.get(target_cell).cloned().unwrap_or(CellValue::Empty);
    match val {
        CellValue::Error(err) => TraceResult::propagated_error(err, vec![target_cell.clone()]),
        other @ (CellValue::Number(_)
        | CellValue::Text(_)
        | CellValue::Boolean(_)
        | CellValue::Empty) => TraceResult::value(other),
    }
}

fn trace_optional_mode_arg(
    args: &[CallArg],
    idx: usize,
    default: f64,
    origin: &CellId,
    values: ValueLookup<'_>,
    symbol_table: &SymbolTable,
) -> Result<f64, TraceResult> {
    match args.get(idx) {
        None | Some(CallArg::Omitted) => Ok(default),
        Some(CallArg::Expr(expr)) => {
            let res = trace_expr(expr, origin, values, symbol_table);
            if let Some(err) = res.as_error() {
                return Err(TraceResult::propagated_error(err, res.direct_cell_causes));
            }
            match res.outcome {
                TraceOutcome::Value(v) => v.strict_number().map_err(TraceResult::local_error),
                TraceOutcome::Unknown => Err(TraceResult {
                    outcome: TraceOutcome::Unknown,
                    direct_cell_causes: Vec::new(),
                    is_explicit_na: false,
                }),
            }
        }
    }
}

fn trace_lookup_search(
    lookup_val: &CellValue,
    lookup_cells: &[CellId],
    lookup_vals: &[CellValue],
    match_mode: MatchMode,
    search_mode: SearchMode,
) -> Result<Option<usize>, TraceResult> {
    match search_mode {
        SearchMode::BinaryAscending | SearchMode::BinaryDescending => {
            for (cell_id, val) in lookup_cells.iter().zip(lookup_vals.iter()) {
                match val {
                    CellValue::Empty => return Err(TraceResult::local_error(ExcelError::Value)),
                    CellValue::Error(err) => {
                        return Err(TraceResult::propagated_error(*err, vec![cell_id.clone()]));
                    }
                    CellValue::Number(n) if !n.is_finite() => {
                        return Err(TraceResult::local_error(ExcelError::Num));
                    }
                    CellValue::Number(_) | CellValue::Text(_) | CellValue::Boolean(_) => {}
                }
            }
        }
        SearchMode::FirstToLast | SearchMode::LastToFirst => {}
    }

    find_match_index(lookup_val, lookup_vals, match_mode, search_mode)
        .map_err(TraceResult::local_error)
}

fn trace_xlookup_call(
    args: &[CallArg],
    origin: &CellId,
    values: ValueLookup<'_>,
    symbol_table: &SymbolTable,
) -> TraceResult {
    let Some(CallArg::Expr(lookup_expr)) = args.first() else {
        return TraceResult::local_error(ExcelError::Value);
    };
    let Some(CallArg::Expr(Expr::Reference(lookup_ref))) = args.get(1) else {
        return TraceResult::local_error(ExcelError::Ref);
    };
    let Some(CallArg::Expr(Expr::Reference(return_ref))) = args.get(2) else {
        return TraceResult::local_error(ExcelError::Ref);
    };

    let lookup_res = trace_expr(lookup_expr, origin, values, symbol_table);
    if let Some(err) = lookup_res.as_error() {
        return TraceResult::propagated_error(err, lookup_res.direct_cell_causes);
    }
    let TraceOutcome::Value(lookup_val) = lookup_res.outcome else {
        return TraceResult {
            outcome: TraceOutcome::Unknown,
            direct_cell_causes: Vec::new(),
            is_explicit_na: false,
        };
    };

    let mm_f = match trace_optional_mode_arg(args, 4, 0.0, origin, values, symbol_table) {
        Ok(v) => v,
        Err(err_res) => return err_res,
    };
    let sm_f = match trace_optional_mode_arg(args, 5, 1.0, origin, values, symbol_table) {
        Ok(v) => v,
        Err(err_res) => return err_res,
    };

    let match_mode = match f64_to_strict_integer(mm_f).and_then(MatchMode::from_mode_int) {
        Ok(m) => m,
        Err(err) => return TraceResult::local_error(err),
    };
    let search_mode = match f64_to_strict_integer(sm_f).and_then(SearchMode::from_mode_int) {
        Ok(m) => m,
        Err(err) => return TraceResult::local_error(err),
    };

    let Ok(lookup_slice) = resolve_table_ref(origin, lookup_ref, symbol_table) else {
        return TraceResult::local_error(ExcelError::Ref);
    };
    let Ok(return_slice) = resolve_table_ref(origin, return_ref, symbol_table) else {
        return TraceResult::local_error(ExcelError::Ref);
    };

    let lookup_vals: Vec<CellValue> = lookup_slice
        .cells
        .iter()
        .map(|cid| values.get(cid).cloned().unwrap_or(CellValue::Empty))
        .collect();

    match trace_lookup_search(
        &lookup_val,
        &lookup_slice.cells,
        &lookup_vals,
        match_mode,
        search_mode,
    ) {
        Ok(Some(idx)) => {
            let Some(ret_cell) = return_slice.cells.get(idx) else {
                return TraceResult::local_error(ExcelError::Ref);
            };
            let val = values.get(ret_cell).cloned().unwrap_or(CellValue::Empty);
            match val {
                CellValue::Error(err) => TraceResult::propagated_error(err, vec![ret_cell.clone()]),
                other @ (CellValue::Number(_)
                | CellValue::Text(_)
                | CellValue::Boolean(_)
                | CellValue::Empty) => TraceResult::value(other),
            }
        }
        Ok(None) => match args.get(3) {
            None | Some(CallArg::Omitted) => TraceResult::local_error(ExcelError::Na),
            Some(CallArg::Expr(not_found_expr)) => {
                trace_expr(not_found_expr, origin, values, symbol_table)
            }
        },
        Err(err_res) => err_res,
    }
}

fn trace_xmatch_call(
    args: &[CallArg],
    origin: &CellId,
    values: ValueLookup<'_>,
    symbol_table: &SymbolTable,
) -> TraceResult {
    let Some(CallArg::Expr(lookup_expr)) = args.first() else {
        return TraceResult::local_error(ExcelError::Value);
    };
    let Some(CallArg::Expr(Expr::Reference(lookup_ref))) = args.get(1) else {
        return TraceResult::local_error(ExcelError::Ref);
    };

    let lookup_res = trace_expr(lookup_expr, origin, values, symbol_table);
    if let Some(err) = lookup_res.as_error() {
        return TraceResult::propagated_error(err, lookup_res.direct_cell_causes);
    }
    let TraceOutcome::Value(lookup_val) = lookup_res.outcome else {
        return TraceResult {
            outcome: TraceOutcome::Unknown,
            direct_cell_causes: Vec::new(),
            is_explicit_na: false,
        };
    };

    let mm_f = match trace_optional_mode_arg(args, 2, 0.0, origin, values, symbol_table) {
        Ok(v) => v,
        Err(err_res) => return err_res,
    };
    let sm_f = match trace_optional_mode_arg(args, 3, 1.0, origin, values, symbol_table) {
        Ok(v) => v,
        Err(err_res) => return err_res,
    };

    let match_mode = match f64_to_strict_integer(mm_f).and_then(MatchMode::from_mode_int) {
        Ok(m) => m,
        Err(err) => return TraceResult::local_error(err),
    };
    let search_mode = match f64_to_strict_integer(sm_f).and_then(SearchMode::from_mode_int) {
        Ok(m) => m,
        Err(err) => return TraceResult::local_error(err),
    };

    let Ok(lookup_slice) = resolve_table_ref(origin, lookup_ref, symbol_table) else {
        return TraceResult::local_error(ExcelError::Ref);
    };
    let lookup_vals: Vec<CellValue> = lookup_slice
        .cells
        .iter()
        .map(|cid| values.get(cid).cloned().unwrap_or(CellValue::Empty))
        .collect();

    match trace_lookup_search(
        &lookup_val,
        &lookup_slice.cells,
        &lookup_vals,
        match_mode,
        search_mode,
    ) {
        Ok(Some(idx)) => TraceResult::value(CellValue::number((idx + 1) as f64)),
        Ok(None) => TraceResult::local_error(ExcelError::Na),
        Err(err_res) => err_res,
    }
}

fn trace_eager_call(
    full_expr: &Expr,
    name: &str,
    args: &[CallArg],
    origin: &CellId,
    values: ValueLookup<'_>,
    symbol_table: &SymbolTable,
) -> TraceResult {
    // Scan eager arguments left-to-right (and ranges in row-major order) for the first error cause.
    for arg in args {
        let CallArg::Expr(arg_expr) = arg else {
            continue;
        };
        if let Expr::Reference(table_ref) = arg_expr {
            if let Ok(slice) = resolve_table_ref(origin, table_ref, symbol_table) {
                for cell_id in &slice.cells {
                    if let Some(CellValue::Error(err)) = values.get(cell_id) {
                        return TraceResult::propagated_error(*err, vec![cell_id.clone()]);
                    }
                }
            }
            continue;
        }
        let res = trace_expr(arg_expr, origin, values, symbol_table);
        if let Some(err) = res.as_error() {
            return TraceResult::propagated_error(err, res.direct_cell_causes);
        }
    }

    // No argument errored; evaluate standard function if known, otherwise fall back without panicking.
    let registry = FunctionRegistry::standard_ref();
    if registry.lookup(name).is_none() {
        return TraceResult {
            outcome: TraceOutcome::Unknown,
            direct_cell_causes: Vec::new(),
            is_explicit_na: false,
        };
    }

    match eval_expr_validated(full_expr, origin, values, symbol_table, registry) {
        Ok(val) => TraceResult::value(val),
        Err(_) => TraceResult {
            outcome: TraceOutcome::Unknown,
            direct_cell_causes: Vec::new(),
            is_explicit_na: false,
        },
    }
}

struct TracedRuntimeError {
    cell_id: CellId,
    sheet: SheetId,
    physical_address: String,
    error: ExcelError,
    origin: RuntimeErrorOrigin,
    root_causes: Vec<CellId>,
    is_explicit_na: bool,
    severity: DiagnosticSeverity,
    formula_expr: Option<String>,
    excel_formula: Option<String>,
}

fn trace_runtime_errors(
    model: &CompiledModel,
    values: ValueLookup<'_>,
    order: &CanonicalOrder<'_>,
) -> Vec<TracedRuntimeError> {
    struct Intermediate {
        error: ExcelError,
        origin: RuntimeErrorOrigin,
        root_causes: Vec<CellId>,
        is_explicit_na: bool,
    }

    let mut traced_map: IndexMap<CellId, Intermediate> = IndexMap::new();

    for cell_id in model.graph.topological_order() {
        let error = match values.get(cell_id) {
            Some(CellValue::Error(err)) => *err,
            Some(
                CellValue::Number(_)
                | CellValue::Text(_)
                | CellValue::Boolean(_)
                | CellValue::Empty,
            )
            | None => continue,
        };

        let trace = match model.grid.get(cell_id).map(|node| &node.payload) {
            Some(CellPayload::Formula(expr)) => {
                trace_expr(expr, cell_id, values, &model.symbol_table)
            }
            Some(CellPayload::Literal(_)) | None => TraceResult::local_error(error),
        };

        if trace.direct_cell_causes.is_empty() {
            let is_explicit_na = error == ExcelError::Na && trace.is_explicit_na;
            traced_map.insert(
                cell_id.clone(),
                Intermediate {
                    error,
                    origin: RuntimeErrorOrigin::Root,
                    root_causes: Vec::new(),
                    is_explicit_na,
                },
            );
        } else {
            let mut roots_set: IndexSet<CellId> = IndexSet::new();
            for cause in &trace.direct_cell_causes {
                match traced_map.get(cause) {
                    Some(upstream) => match upstream.origin {
                        RuntimeErrorOrigin::Root => {
                            roots_set.insert(cause.clone());
                        }
                        RuntimeErrorOrigin::Propagated => {
                            for root in &upstream.root_causes {
                                roots_set.insert(root.clone());
                            }
                        }
                    },
                    None => {
                        roots_set.insert(cause.clone());
                    }
                }
            }
            let mut root_causes: Vec<CellId> = roots_set.into_iter().collect();
            root_causes.sort_by_key(|cid| order.cell_key(cid));
            traced_map.insert(
                cell_id.clone(),
                Intermediate {
                    error,
                    origin: RuntimeErrorOrigin::Propagated,
                    root_causes,
                    is_explicit_na: false,
                },
            );
        }
    }

    // Explicit NA() escalation invariant: root NA() stays Warning iff zero downstream errored cells cite it.
    let mut cited_roots: HashSet<CellId> = HashSet::new();
    for entry in traced_map.values() {
        if entry.origin == RuntimeErrorOrigin::Propagated {
            for root in &entry.root_causes {
                cited_roots.insert(root.clone());
            }
        }
    }

    let mut out = Vec::with_capacity(traced_map.len());
    for (cell_id, entry) in traced_map {
        let severity = if entry.origin == RuntimeErrorOrigin::Root
            && entry.is_explicit_na
            && !cited_roots.contains(&cell_id)
        {
            DiagnosticSeverity::Warning
        } else {
            DiagnosticSeverity::Error
        };

        let sheet = model
            .symbol_table
            .get_sheet(&cell_id.table)
            .cloned()
            .unwrap_or_else(|| {
                model
                    .grid
                    .get(&cell_id)
                    .map(|n| n.sheet.clone())
                    .unwrap_or_else(|| SheetId::from(""))
            });
        let physical_address = model
            .layout_map
            .get_cell(&cell_id)
            .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
            .unwrap_or_default();
        let formula_expr = model
            .grid
            .get(&cell_id)
            .and_then(|node| match &node.payload {
                CellPayload::Formula(expr) => Some(expr.to_string()),
                CellPayload::Literal(_) => None,
            });
        let excel_formula = model.lowered_map.get(&cell_id).map(ToString::to_string);

        out.push(TracedRuntimeError {
            cell_id,
            sheet,
            physical_address,
            error: entry.error,
            origin: entry.origin,
            root_causes: entry.root_causes,
            is_explicit_na: entry.is_explicit_na,
            severity,
            formula_expr,
            excel_formula,
        });
    }

    out
}

fn runtime_error_to_diagnostic(err: &TracedRuntimeError) -> Diagnostic {
    let message = match err.origin {
        RuntimeErrorOrigin::Root => {
            if err.is_explicit_na {
                match err.severity {
                    DiagnosticSeverity::Warning => format!(
                        "Explicit NA() guard evaluated to {} (unpropagated)",
                        err.error
                    ),
                    DiagnosticSeverity::Error => format!(
                        "Explicit NA() evaluated to {} and propagated to downstream cells",
                        err.error
                    ),
                }
            } else {
                format!("Root runtime error {}", err.error)
            }
        }
        RuntimeErrorOrigin::Propagated => {
            let roots_str = err
                .root_causes
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "Propagated runtime error {} from root(s): {roots_str}",
                err.error
            )
        }
    };

    Diagnostic {
        code: DiagnosticCode::RuntimeError,
        severity: err.severity,
        origin: Some(err.origin),
        excel_error: Some(err.error),
        is_explicit_na: Some(err.is_explicit_na),
        sheet: Some(err.sheet.clone()),
        table: Some(err.cell_id.table.clone()),
        coordinate: Some(err.cell_id.clone()),
        physical_address: Some(err.physical_address.clone()),
        root_causes: err.root_causes.clone(),
        message,
    }
}

/// Fast-path check for whether any error-severity runtime error exists under `values`.
#[must_use]
pub(crate) fn has_errors_with(model: &CompiledModel, values: ValueLookup<'_>) -> bool {
    let mut saw_na = false;
    for cell_id in model.graph.topological_order() {
        match values.get(cell_id) {
            Some(CellValue::Error(ExcelError::Na)) => {
                saw_na = true;
            }
            Some(CellValue::Error(
                ExcelError::Div0
                | ExcelError::Value
                | ExcelError::Ref
                | ExcelError::Num
                | ExcelError::Name,
            )) => {
                return true;
            }
            Some(
                CellValue::Number(_)
                | CellValue::Text(_)
                | CellValue::Boolean(_)
                | CellValue::Empty,
            )
            | None => {}
        }
    }
    if !saw_na {
        return false;
    }
    let order = CanonicalOrder::new(model);
    trace_runtime_errors(model, values, &order)
        .into_iter()
        .any(|e| e.severity == DiagnosticSeverity::Error)
}

/// Returns `(error_count, root_error_count, sample_roots)` for strict workbook emission failure.
#[must_use]
pub(crate) fn strict_check_failure_summary(
    model: &CompiledModel,
) -> Option<(usize, usize, Vec<CellId>)> {
    if !has_errors_with(model, ValueLookup::Full(model.evaluated.values())) {
        return None;
    }
    let order = CanonicalOrder::new(model);
    let mut traced =
        trace_runtime_errors(model, ValueLookup::Full(model.evaluated.values()), &order);
    traced.sort_by_key(|e| order.cell_key(&e.cell_id));

    let error_count = traced
        .iter()
        .filter(|e| e.severity == DiagnosticSeverity::Error)
        .count();
    let roots: Vec<CellId> = traced
        .iter()
        .filter(|e| e.severity == DiagnosticSeverity::Error && e.origin == RuntimeErrorOrigin::Root)
        .map(|e| e.cell_id.clone())
        .collect();
    let root_error_count = roots.len();
    let sample_roots = roots.into_iter().take(MAX_CHECK_TARGETS).collect();
    Some((error_count, root_error_count, sample_roots))
}

/// Computes root-first ordered [`CellError`] records for `CompiledModel::errors` and `RecomputedModel::errors`.
#[must_use]
pub(crate) fn errors_with(model: &CompiledModel, values: ValueLookup<'_>) -> Vec<CellError> {
    let order = CanonicalOrder::new(model);
    let mut traced = trace_runtime_errors(model, values, &order);
    traced.sort_by_key(|e| {
        let origin_rank = match e.origin {
            RuntimeErrorOrigin::Root => 0u8,
            RuntimeErrorOrigin::Propagated => 1u8,
        };
        (origin_rank, e.severity, order.cell_key(&e.cell_id))
    });

    traced
        .into_iter()
        .map(|e| CellError {
            coordinate: e.cell_id,
            sheet: e.sheet,
            physical_address: e.physical_address,
            error: e.error,
            origin: e.origin,
            root_causes: e.root_causes,
            formula_expr: e.formula_expr,
            excel_formula: e.excel_formula,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Static / Layout / AST Diagnostics
// ---------------------------------------------------------------------------

fn format_col_span(start_col: u32, end_col: u32) -> String {
    let c1 = col_to_excel_col(start_col);
    if start_col == end_col {
        c1
    } else {
        format!("{c1}..{}", col_to_excel_col(end_col))
    }
}

fn collect_layout_diagnostics(model: &CompiledModel, out: &mut Vec<Diagnostic>) {
    let wrap_counts = collect_wrap_counts(model);

    for sheet_spec in &model.manifest.sheets {
        let sheet_id = SheetId::from(sheet_spec.name.as_str());
        let geom = build_sheet_geometry(model, sheet_spec);
        if geom.placed_tables.is_empty() {
            continue;
        }

        // 1. Print scale & page overflow diagnostics
        if let Some(print_layout) = geom.sheet_layout.and_then(|sl| sl.print.as_ref())
            && let Some(area) = print_layout.print_area
        {
            let print_metrics =
                compute_sheet_print_metrics(model, &geom, print_layout, area, &wrap_counts);
            if print_metrics.is_low_scale() {
                let est_pct = print_metrics.est_pct();
                out.push(Diagnostic {
                    code: DiagnosticCode::PrintLowScale,
                    severity: DiagnosticSeverity::Warning,
                    origin: None,
                    excel_error: None,
                    is_explicit_na: None,
                    sheet: Some(sheet_id.clone()),
                    table: None,
                    coordinate: None,
                    physical_address: None,
                    root_causes: Vec::new(),
                    message: format!(
                        "Estimated print scale ~{est_pct}% is below 60% on sheet '{sheet_id}'"
                    ),
                });
            }
            if let PrintFitMetrics::FitWidth { groups, .. } = print_metrics {
                for g in groups {
                    if g.is_diagnostic_overflow() {
                        out.push(Diagnostic {
                            code: DiagnosticCode::PrintPageOverflow,
                            severity: DiagnosticSeverity::Warning,
                            origin: None,
                            excel_error: None,
                            is_explicit_na: None,
                            sheet: Some(sheet_id.clone()),
                            table: None,
                            coordinate: None,
                            physical_address: None,
                            root_causes: Vec::new(),
                            message: format!(
                                "Page group P{} spans {} rows (~{:.2} pages) on sheet '{sheet_id}'",
                                g.group_num, g.group_rows, g.est_pages
                            ),
                        });
                    }
                }
            }
        }

        // 2. Subtitle overflow diagnostics
        for sub in collect_subtitle_overflows(model, &geom) {
            out.push(Diagnostic {
                code: DiagnosticCode::SubtitleOverflow,
                severity: DiagnosticSeverity::Warning,
                origin: None,
                excel_error: None,
                is_explicit_na: None,
                sheet: Some(sheet_id.clone()),
                table: Some(sub.table_id.clone()),
                coordinate: None,
                physical_address: None,
                root_causes: Vec::new(),
                message: format!(
                    "Subtitle width {:.2} ({}ch) exceeds available runway {:.2} through column {} for table '{}'",
                    sub.required_width,
                    sub.max_chars,
                    sub.available_runway_width,
                    col_to_excel_col(sub.runway_end_col),
                    sub.table_id
                ),
            });
        }

        // 3. Header group banner clip diagnostics
        for clip in collect_header_group_clips(model, &geom) {
            let span = format_col_span(clip.phys_start, clip.phys_end);
            out.push(Diagnostic {
                code: DiagnosticCode::HeaderClip,
                severity: DiagnosticSeverity::Warning,
                origin: None,
                excel_error: None,
                is_explicit_na: None,
                sheet: Some(sheet_id.clone()),
                table: Some(clip.table_id.clone()),
                coordinate: None,
                physical_address: None,
                root_causes: Vec::new(),
                message: format!(
                    "Group banner '{}' requires width {:.2} but columns {span} provide {:.2} in table '{}'",
                    clip.label, clip.required_width, clip.available_width, clip.table_id
                ),
            });
        }

        // 4. Grid measure text inflation diagnostics
        for inf in collect_grid_measure_text_inflations(model, &geom) {
            let physical_address = model
                .layout_map
                .get_cell(&inf.cell_id)
                .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
                .unwrap_or_default();
            out.push(Diagnostic {
                code: DiagnosticCode::GridMeasureTextInflation,
                severity: DiagnosticSeverity::Warning,
                origin: None,
                excel_error: None,
                is_explicit_na: None,
                sheet: Some(sheet_id.clone()),
                table: Some(inf.cell_id.table.clone()),
                coordinate: Some(inf.cell_id),
                physical_address: Some(physical_address),
                root_causes: Vec::new(),
                message: format!(
                    "Measure text requires width {:.2}, inflating uniform grid width to {:.2} above non-text floor {:.2}",
                    inf.required_width, inf.uniform_width, inf.non_text_floor_width
                ),
            });
        }
    }
}

fn collect_formula_complexity_diagnostics(model: &CompiledModel, out: &mut Vec<Diagnostic>) {
    for sheet_spec in &model.manifest.sheets {
        let sheet_id = SheetId::from(sheet_spec.name.as_str());
        for table_id in sheet_spec.table_ids() {
            let Some(table_spec) = model.tables.get(table_id) else {
                continue;
            };
            for row in &table_spec.rows {
                let RowSpec::Data(data_row) = row else {
                    continue;
                };
                for col in &table_spec.columns {
                    let ColumnSpec::Data(data_col) = col else {
                        continue;
                    };
                    let cell_id = CellId::new(
                        table_spec.id.clone(),
                        data_row.id.clone(),
                        data_col.id.clone(),
                    );
                    let Some(cell_node) = model.grid.get(&cell_id) else {
                        continue;
                    };
                    let CellPayload::Formula(expr) = &cell_node.payload else {
                        continue;
                    };
                    let ref_count = collect_references(expr).len();
                    let utf16_len = model.lowered_map.get(&cell_id).map_or(0, |f| {
                        f.strip_prefix('=').unwrap_or(f).encode_utf16().count()
                    });

                    let exceeds_refs = ref_count > FORMULA_COMPLEXITY_MAX_REFS;
                    let exceeds_utf16 = utf16_len > FORMULA_COMPLEXITY_MAX_UTF16;
                    if !exceeds_refs && !exceeds_utf16 {
                        continue;
                    }

                    let message = match (exceeds_refs, exceeds_utf16) {
                        (true, true) => format!(
                            "Formula has {ref_count} references (>{FORMULA_COMPLEXITY_MAX_REFS}) and {utf16_len} UTF-16 code units (>{FORMULA_COMPLEXITY_MAX_UTF16})"
                        ),
                        (true, false) => format!(
                            "Formula has {ref_count} references (exceeds threshold of {FORMULA_COMPLEXITY_MAX_REFS})"
                        ),
                        (false, true) => format!(
                            "Lowered formula length is {utf16_len} UTF-16 code units (exceeds threshold of {FORMULA_COMPLEXITY_MAX_UTF16})"
                        ),
                        (false, false) => unreachable!("checked above"),
                    };

                    let physical_address = model
                        .layout_map
                        .get_cell(&cell_id)
                        .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
                        .unwrap_or_default();

                    out.push(Diagnostic {
                        code: DiagnosticCode::FormulaComplexity,
                        severity: DiagnosticSeverity::Warning,
                        origin: None,
                        excel_error: None,
                        is_explicit_na: None,
                        sheet: Some(sheet_id.clone()),
                        table: Some(table_spec.id.clone()),
                        coordinate: Some(cell_id),
                        physical_address: Some(physical_address),
                        root_causes: Vec::new(),
                        message,
                    });
                }
            }
        }
    }
}

fn is_non_null_literal_override(row: &DataRowSpec, col_id: &ColId) -> bool {
    match row.cells.get(col_id) {
        Some(CellInput::Literal(
            ValueLiteral::Number(_) | ValueLiteral::String(_) | ValueLiteral::Boolean(_),
        )) => true,
        Some(CellInput::Detailed(d)) => matches!(
            d.value,
            Some(ValueLiteral::Number(_) | ValueLiteral::String(_) | ValueLiteral::Boolean(_))
        ),
        Some(CellInput::Literal(ValueLiteral::Null)) | None => false,
    }
}

fn is_formula_cell_in_vector(row: &DataRowSpec, col_id: &ColId) -> bool {
    match row.cells.get(col_id) {
        None => true,
        Some(CellInput::Detailed(d)) => d.expr.is_some(),
        Some(CellInput::Literal(_)) => false,
    }
}

fn collect_vector_literal_override_diagnostics(model: &CompiledModel, out: &mut Vec<Diagnostic>) {
    for sheet_spec in &model.manifest.sheets {
        let sheet_id = SheetId::from(sheet_spec.name.as_str());
        for table_id in sheet_spec.table_ids() {
            let Some(table_spec) = model.tables.get(table_id) else {
                continue;
            };
            let measure_cols: Vec<&DataColumnSpec> = table_spec
                .columns
                .iter()
                .filter_map(|c| match c {
                    ColumnSpec::Data(d) if d.role.is_measure() => Some(d),
                    ColumnSpec::Data(_) | ColumnSpec::Gutter => None,
                })
                .collect();
            let data_rows: Vec<&DataRowSpec> = table_spec
                .rows
                .iter()
                .filter_map(|r| match r {
                    RowSpec::Data(d) => Some(d),
                    RowSpec::SectionHeader(_) | RowSpec::Gutter => None,
                })
                .collect();

            let mut flagged: IndexMap<CellId, &'static str> = IndexMap::new();

            // Row-vector rules (`row.expr`)
            for row in &data_rows {
                if row.expr.is_none()
                    || !measure_cols
                        .iter()
                        .any(|col| !row.cells.contains_key(&col.id))
                {
                    continue;
                }
                let first_formula = measure_cols
                    .iter()
                    .position(|col| is_formula_cell_in_vector(row, &col.id));
                let last_formula = measure_cols
                    .iter()
                    .rposition(|col| is_formula_cell_in_vector(row, &col.id));
                if let (Some(first), Some(last)) = (first_formula, last_formula) {
                    for (idx, col) in measure_cols.iter().enumerate() {
                        if first < idx && idx < last && is_non_null_literal_override(row, &col.id) {
                            let cell_id =
                                CellId::new(table_spec.id.clone(), row.id.clone(), col.id.clone());
                            flagged.entry(cell_id).or_insert("row");
                        }
                    }
                }
            }

            // Column-vector rules (`col.expr`)
            for col in &measure_cols {
                if col.expr.is_none()
                    || !data_rows.iter().any(|row| !row.cells.contains_key(&col.id))
                {
                    continue;
                }
                let first_formula = data_rows
                    .iter()
                    .position(|row| is_formula_cell_in_vector(row, &col.id));
                let last_formula = data_rows
                    .iter()
                    .rposition(|row| is_formula_cell_in_vector(row, &col.id));
                if let (Some(first), Some(last)) = (first_formula, last_formula) {
                    for (r_idx, row) in data_rows.iter().enumerate() {
                        if first < r_idx
                            && r_idx < last
                            && is_non_null_literal_override(row, &col.id)
                        {
                            let cell_id =
                                CellId::new(table_spec.id.clone(), row.id.clone(), col.id.clone());
                            flagged
                                .entry(cell_id)
                                .and_modify(|axis| {
                                    if *axis == "row" {
                                        *axis = "row and column";
                                    }
                                })
                                .or_insert("column");
                        }
                    }
                }
            }

            for (cell_id, axis) in flagged {
                let physical_address = model
                    .layout_map
                    .get_cell(&cell_id)
                    .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
                    .unwrap_or_default();
                out.push(Diagnostic {
                    code: DiagnosticCode::VectorLiteralOverride,
                    severity: DiagnosticSeverity::Warning,
                    origin: None,
                    excel_error: None,
                    is_explicit_na: None,
                    sheet: Some(sheet_id.clone()),
                    table: Some(table_spec.id.clone()),
                    coordinate: Some(cell_id),
                    physical_address: Some(physical_address),
                    root_causes: Vec::new(),
                    message: format!(
                        "Hardcoded literal overrides interior {axis} vector formula rule"
                    ),
                });
            }
        }
    }
}

fn table_unreferenced_inputs(model: &CompiledModel, table_spec: &TableSpec) -> Vec<CellId> {
    let mut results = Vec::new();
    for row in &table_spec.rows {
        let RowSpec::Data(data_row) = row else {
            continue;
        };
        for col in &table_spec.columns {
            let ColumnSpec::Data(data_col) = col else {
                continue;
            };
            if !data_col.role.is_measure() {
                continue;
            }
            let cell_id = CellId::new(
                table_spec.id.clone(),
                data_row.id.clone(),
                data_col.id.clone(),
            );
            let Some(cell_node) = model.grid.get(&cell_id) else {
                continue;
            };
            let is_non_null_literal = match &cell_node.payload {
                CellPayload::Literal(
                    ValueLiteral::Number(_) | ValueLiteral::String(_) | ValueLiteral::Boolean(_),
                ) => true,
                CellPayload::Literal(ValueLiteral::Null) | CellPayload::Formula(_) => false,
            };
            if is_non_null_literal && model.graph.dependents_of(&cell_id).is_empty() {
                results.push(cell_id);
            }
        }
    }
    results
}

fn validate_sheet_allowlist<'a>(
    model: &'a CompiledModel,
    sheets: Option<&[SheetId]>,
) -> Result<Option<IndexSet<&'a str>>, InspectionError> {
    let Some(req_sheets) = sheets else {
        return Ok(None);
    };
    let known_sheets: HashMap<&str, &str> = model
        .manifest
        .sheets
        .iter()
        .map(|s| (s.name.as_str(), s.name.as_str()))
        .collect();
    let mut allowed = IndexSet::with_capacity(req_sheets.len());
    for sheet in req_sheets {
        let Some(&canonical) = known_sheets.get(sheet.as_str()) else {
            return Err(InspectionError::SheetNotFound(sheet.clone()));
        };
        allowed.insert(canonical);
    }
    Ok(Some(allowed))
}

fn validate_table_allowlist<'a>(
    model: &'a CompiledModel,
    tables: Option<&[TableId]>,
) -> Result<Option<IndexSet<&'a TableId>>, InspectionError> {
    let Some(req_tables) = tables else {
        return Ok(None);
    };
    let mut allowed = IndexSet::with_capacity(req_tables.len());
    for table in req_tables {
        let Some((canonical, _)) = model.tables.get_key_value(table) else {
            return Err(InspectionError::TableNotFound(table.clone()));
        };
        allowed.insert(canonical);
    }
    Ok(Some(allowed))
}

/// Returns all non-null measure literal cells with zero downstream dependents in canonical order.
pub(crate) fn unreferenced_inputs(
    model: &CompiledModel,
    sheets: Option<&[SheetId]>,
    tables: Option<&[TableId]>,
) -> Result<Vec<CellId>, InspectionError> {
    let sheet_filter = validate_sheet_allowlist(model, sheets)?;
    let table_filter = validate_table_allowlist(model, tables)?;
    let unfiltered = sheet_filter.is_none() && table_filter.is_none();

    let mut out = Vec::new();
    for sheet_spec in &model.manifest.sheets {
        let include_sheet = unfiltered
            || sheet_filter
                .as_ref()
                .is_some_and(|set| set.contains(sheet_spec.name.as_str()));
        for tid in sheet_spec.table_ids() {
            let include_table =
                include_sheet || table_filter.as_ref().is_some_and(|set| set.contains(tid));
            if !include_table {
                continue;
            }
            if let Some(table_spec) = model.tables.get(tid) {
                out.extend(table_unreferenced_inputs(model, table_spec));
            }
        }
    }
    Ok(out)
}

fn collect_all_diagnostics(
    model: &CompiledModel,
    values: ValueLookup<'_>,
    input_tables: Option<&IndexSet<&TableId>>,
) -> Vec<Diagnostic> {
    let order = CanonicalOrder::new(model);
    let mut diagnostics = Vec::new();

    // 1. Runtime errors (with AST error-origin tracing & explicit NA() escalation)
    for rt in trace_runtime_errors(model, values, &order) {
        diagnostics.push(runtime_error_to_diagnostic(&rt));
    }

    // 2. Layout & print diagnostics (immutable base Pass 5 geometry)
    collect_layout_diagnostics(model, &mut diagnostics);

    // 3. Formula complexity & interior vector literal overrides (immutable base AST/table specs)
    collect_formula_complexity_diagnostics(model, &mut diagnostics);
    collect_vector_literal_override_diagnostics(model, &mut diagnostics);

    // 4. Opt-in unreferenced inputs
    if let Some(input_table_set) = input_tables
        && !input_table_set.is_empty()
    {
        for sheet_spec in &model.manifest.sheets {
            let sheet_id = SheetId::from(sheet_spec.name.as_str());
            for tid in sheet_spec.table_ids() {
                if !input_table_set.contains(tid) {
                    continue;
                }
                let Some(table_spec) = model.tables.get(tid) else {
                    continue;
                };
                for cell_id in table_unreferenced_inputs(model, table_spec) {
                    let physical_address = model
                        .layout_map
                        .get_cell(&cell_id)
                        .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
                        .unwrap_or_default();
                    diagnostics.push(Diagnostic {
                        code: DiagnosticCode::UnreferencedInput,
                        severity: DiagnosticSeverity::Warning,
                        origin: None,
                        excel_error: None,
                        is_explicit_na: None,
                        sheet: Some(sheet_id.clone()),
                        table: Some(table_spec.id.clone()),
                        coordinate: Some(cell_id),
                        physical_address: Some(physical_address),
                        root_causes: Vec::new(),
                        message: "Input cell has no downstream formula dependents".to_string(),
                    });
                }
            }
        }
    }

    diagnostics.sort_by_key(|d| order.diagnostic_key(d));
    diagnostics
}

pub(crate) fn collect_base_diagnostics(model: &CompiledModel) -> Vec<Diagnostic> {
    collect_all_diagnostics(model, ValueLookup::Full(model.evaluated.values()), None)
}

fn apply_diagnostic_filter(
    all: Vec<Diagnostic>,
    filter: &DiagnosticFilter,
    sheet_filter: Option<&IndexSet<&str>>,
    table_filter: Option<&IndexSet<&TableId>>,
) -> Vec<Diagnostic> {
    let code_filter: Option<HashSet<DiagnosticCode>> = filter
        .codes
        .as_ref()
        .map(|codes| codes.iter().copied().collect());
    let has_scope_filter = sheet_filter.is_some() || table_filter.is_some();

    all.into_iter()
        .filter(|d| {
            if let Some(ref codes) = code_filter
                && !codes.contains(&d.code)
            {
                return false;
            }
            if let Some(sev) = filter.severity
                && d.severity != sev
            {
                return false;
            }
            if filter.roots_only && d.origin == Some(RuntimeErrorOrigin::Propagated) {
                return false;
            }
            if has_scope_filter {
                let in_sheet = sheet_filter
                    .is_some_and(|set| d.sheet.as_ref().is_some_and(|s| set.contains(s.as_str())));
                let in_table = table_filter
                    .is_some_and(|set| d.table.as_ref().is_some_and(|t| set.contains(t)));
                if !in_sheet && !in_table {
                    return false;
                }
            }
            true
        })
        .collect()
}

pub(crate) fn filter_diagnostics(
    model: &CompiledModel,
    all: Vec<Diagnostic>,
    filter: &DiagnosticFilter,
) -> Result<Vec<Diagnostic>, InspectionError> {
    let sheet_filter = validate_sheet_allowlist(model, filter.sheets.as_deref())?;
    let table_filter = validate_table_allowlist(model, filter.tables.as_deref())?;
    Ok(apply_diagnostic_filter(
        all,
        filter,
        sheet_filter.as_ref(),
        table_filter.as_ref(),
    ))
}

pub(crate) fn diagnostics_with(
    model: &CompiledModel,
    values: ValueLookup<'_>,
    filter: &DiagnosticFilter,
) -> Result<Vec<Diagnostic>, InspectionError> {
    let sheet_filter = validate_sheet_allowlist(model, filter.sheets.as_deref())?;
    let table_filter = validate_table_allowlist(model, filter.tables.as_deref())?;
    let input_table_filter = validate_table_allowlist(model, filter.input_tables.as_deref())?;

    let all = collect_all_diagnostics(model, values, input_table_filter.as_ref());
    Ok(apply_diagnostic_filter(
        all,
        filter,
        sheet_filter.as_ref(),
        table_filter.as_ref(),
    ))
}

pub(crate) fn check_with(
    model: &CompiledModel,
    values: ValueLookup<'_>,
    options: &CheckOptions,
) -> Result<CheckReport, InspectionError> {
    let input_table_filter = validate_table_allowlist(model, options.input_tables.as_deref())?;
    let all = collect_all_diagnostics(model, values, input_table_filter.as_ref());
    Ok(build_check_report(&all))
}

/// Computes `(error_count, root_error_count, warning_count, diagnostics_by_code)` from a
/// pre-collected diagnostic list.
#[must_use]
pub(crate) fn summary_rollups_from_diagnostics(
    all: &[Diagnostic],
) -> (usize, usize, usize, IndexMap<DiagnosticCode, usize>) {
    let report = build_check_report(all);

    let mut counts_by_code: HashMap<DiagnosticCode, usize> = HashMap::new();
    for d in all {
        *counts_by_code.entry(d.code).or_insert(0) += 1;
    }

    let mut diagnostics_by_code = IndexMap::new();
    for code in DiagnosticCode::ALL {
        if let Some(&count) = counts_by_code.get(&code)
            && count > 0
        {
            diagnostics_by_code.insert(code, count);
        }
    }

    (
        report.error_count,
        report.root_error_count,
        report.warning_count,
        diagnostics_by_code,
    )
}

fn build_check_report(diagnostics: &[Diagnostic]) -> CheckReport {
    let mut error_count = 0usize;
    let mut root_error_count = 0usize;
    let mut warning_count = 0usize;

    let mut groups: IndexMap<(DiagnosticSeverity, DiagnosticCode), Vec<&Diagnostic>> =
        IndexMap::new();

    for d in diagnostics {
        match d.severity {
            DiagnosticSeverity::Error => {
                error_count += 1;
                if d.code == DiagnosticCode::RuntimeError
                    && d.origin == Some(RuntimeErrorOrigin::Root)
                {
                    root_error_count += 1;
                }
            }
            DiagnosticSeverity::Warning => {
                warning_count += 1;
            }
        }
        groups.entry((d.severity, d.code)).or_default().push(d);
    }

    let mut ordered_keys: Vec<(DiagnosticSeverity, DiagnosticCode)> =
        groups.keys().copied().collect();
    ordered_keys.sort();

    let mut items = Vec::with_capacity(ordered_keys.len());
    for (severity, code) in ordered_keys {
        let Some(group) = groups.get(&(severity, code)) else {
            continue;
        };
        let count = group.len();
        let (root_count, unique_targets) = collect_group_targets(code, severity, group);
        let total_unique = unique_targets.len();
        let affected_targets: Vec<String> =
            unique_targets.into_iter().take(MAX_CHECK_TARGETS).collect();
        let truncated_count = total_unique.saturating_sub(affected_targets.len());
        let next_action = build_next_action(code, severity, group);

        items.push(CheckItem {
            code,
            severity,
            count,
            root_count,
            affected_targets,
            truncated_count,
            next_action,
        });
    }

    let status = if error_count > 0 {
        CheckStatus::Errors
    } else if warning_count > 0 {
        CheckStatus::Warnings
    } else {
        CheckStatus::Clean
    };

    CheckReport {
        status,
        error_count,
        root_error_count,
        warning_count,
        items,
    }
}

fn collect_group_targets(
    code: DiagnosticCode,
    severity: DiagnosticSeverity,
    group: &[&Diagnostic],
) -> (Option<usize>, IndexSet<String>) {
    let mut targets = IndexSet::new();
    match (code, severity) {
        (DiagnosticCode::RuntimeError, DiagnosticSeverity::Error) => {
            let mut roots = 0usize;
            for d in group {
                if d.origin == Some(RuntimeErrorOrigin::Root) {
                    roots += 1;
                    if let Some(coord) = &d.coordinate {
                        targets.insert(coord.to_string());
                    }
                }
            }
            (Some(roots), targets)
        }
        (DiagnosticCode::RuntimeError, DiagnosticSeverity::Warning) => {
            for d in group {
                if let Some(coord) = &d.coordinate {
                    targets.insert(coord.to_string());
                }
            }
            (Some(group.len()), targets)
        }
        (
            DiagnosticCode::PrintLowScale | DiagnosticCode::PrintPageOverflow,
            DiagnosticSeverity::Error | DiagnosticSeverity::Warning,
        ) => {
            for d in group {
                if let Some(sheet) = &d.sheet {
                    targets.insert(sheet.to_string());
                }
            }
            (None, targets)
        }
        (
            DiagnosticCode::SubtitleOverflow | DiagnosticCode::HeaderClip,
            DiagnosticSeverity::Error | DiagnosticSeverity::Warning,
        ) => {
            for d in group {
                if let Some(table) = &d.table {
                    targets.insert(table.to_string());
                }
            }
            (None, targets)
        }
        (
            DiagnosticCode::GridMeasureTextInflation
            | DiagnosticCode::FormulaComplexity
            | DiagnosticCode::VectorLiteralOverride
            | DiagnosticCode::UnreferencedInput,
            DiagnosticSeverity::Error | DiagnosticSeverity::Warning,
        ) => {
            for d in group {
                if let Some(coord) = &d.coordinate {
                    targets.insert(coord.to_string());
                }
            }
            (None, targets)
        }
    }
}

fn build_next_action(
    code: DiagnosticCode,
    severity: DiagnosticSeverity,
    group: &[&Diagnostic],
) -> NextAction {
    match code {
        DiagnosticCode::RuntimeError => NextAction::Diagnostics {
            codes: vec![DiagnosticCode::RuntimeError],
            severity: Some(severity),
            roots_only: true,
            sheets: Vec::new(),
            tables: Vec::new(),
        },
        DiagnosticCode::PrintLowScale
        | DiagnosticCode::PrintPageOverflow
        | DiagnosticCode::SubtitleOverflow
        | DiagnosticCode::HeaderClip => {
            let sheets: IndexSet<SheetId> = group.iter().filter_map(|d| d.sheet.clone()).collect();
            NextAction::Layout {
                sheets: sheets.into_iter().collect(),
            }
        }
        DiagnosticCode::GridMeasureTextInflation
        | DiagnosticCode::FormulaComplexity
        | DiagnosticCode::VectorLiteralOverride => NextAction::Diagnostics {
            codes: vec![code],
            severity: None,
            roots_only: false,
            sheets: Vec::new(),
            tables: Vec::new(),
        },
        DiagnosticCode::UnreferencedInput => {
            let tables: IndexSet<TableId> = group.iter().filter_map(|d| d.table.clone()).collect();
            NextAction::UnreferencedInputs {
                tables: tables.into_iter().collect(),
            }
        }
    }
}
