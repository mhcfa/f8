//! Pure on-demand diagnostic engine, AST error-origin tracer, and bounded health triage.

mod error_trace;
mod formula;
mod layout;

use std::collections::{HashMap, HashSet};
use std::fmt;

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use crate::compiler::compiled::CompiledModel;
use crate::compiler::compiled::error::InspectionError;
use crate::compiler::compiled::layout_metrics::format_code_span;
use crate::compiler::eval::ValueLookup;
use crate::compiler::ir::id::CellId;
use crate::compiler::lowering::address::format_sheet_address;
use crate::expr::ast::format_number_literal;
use crate::functions::FunctionRegistry;
use crate::model::format::FormatPreset;
use crate::model::id::{ColId, RowId, SheetId, TableId};
use crate::model::table::{ColumnSpec, RowSpec};
use crate::value::format::rounds_to_zero_under_preset;
use crate::value::{CellValue, ExcelError};

pub(crate) use error_trace::{errors_with, has_errors_with, strict_check_failure_summary};
pub(crate) use formula::unreferenced_inputs;
pub use formula::{FORMULA_COMPLEXITY_MAX_REFS, FORMULA_COMPLEXITY_MAX_UTF16};

/// Maximum number of affected target strings included per [`CheckItem`].
pub const MAX_CHECK_TARGETS: usize = 5;

/// Minimum absolute magnitude required before `BASIS_POINTS_ROUNDED_ZERO` fires,
/// ignoring exact zero and IEEE-754 floating-point cancellation noise.
const BASIS_POINTS_ZERO_NOISE_EPS: f64 = 1e-9;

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
    AutoMixedColumnRoles,
    StackedColumnMisalignment,
    SubtotalDoubleCount,
    IferrorZeroInDistribution,
    DeadVectorExpr,
    FormulaComplexity,
    VectorLiteralOverride,
    FormulaHardcodedLiteral,
    BasisPointsRoundedZero,
    UnreferencedInput,
}

impl DiagnosticCode {
    /// All diagnostic codes in canonical discriminant order.
    pub const ALL: [Self; 16] = [
        Self::RuntimeError,
        Self::PrintLowScale,
        Self::PrintPageOverflow,
        Self::SubtitleOverflow,
        Self::HeaderClip,
        Self::GridMeasureTextInflation,
        Self::AutoMixedColumnRoles,
        Self::StackedColumnMisalignment,
        Self::SubtotalDoubleCount,
        Self::IferrorZeroInDistribution,
        Self::DeadVectorExpr,
        Self::FormulaComplexity,
        Self::VectorLiteralOverride,
        Self::FormulaHardcodedLiteral,
        Self::BasisPointsRoundedZero,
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
            Self::AutoMixedColumnRoles => "AUTO_MIXED_COLUMN_ROLES",
            Self::StackedColumnMisalignment => "STACKED_COLUMN_MISALIGNMENT",
            Self::SubtotalDoubleCount => "SUBTOTAL_DOUBLE_COUNT",
            Self::IferrorZeroInDistribution => "IFERROR_ZERO_IN_DISTRIBUTION",
            Self::DeadVectorExpr => "DEAD_VECTOR_EXPR",
            Self::FormulaComplexity => "FORMULA_COMPLEXITY",
            Self::VectorLiteralOverride => "VECTOR_LITERAL_OVERRIDE",
            Self::FormulaHardcodedLiteral => "FORMULA_HARDCODED_LITERAL",
            Self::BasisPointsRoundedZero => "BASIS_POINTS_ROUNDED_ZERO",
            Self::UnreferencedInput => "UNREFERENCED_INPUT",
        }
    }

    /// Returns `true` for layout and print geometry diagnostic codes surfaced in `to_markdown("layout")`.
    #[must_use]
    pub const fn is_layout(self) -> bool {
        match self {
            Self::PrintLowScale
            | Self::PrintPageOverflow
            | Self::SubtitleOverflow
            | Self::HeaderClip
            | Self::GridMeasureTextInflation
            | Self::AutoMixedColumnRoles
            | Self::StackedColumnMisalignment => true,
            Self::RuntimeError
            | Self::SubtotalDoubleCount
            | Self::IferrorZeroInDistribution
            | Self::DeadVectorExpr
            | Self::FormulaComplexity
            | Self::VectorLiteralOverride
            | Self::FormulaHardcodedLiteral
            | Self::BasisPointsRoundedZero
            | Self::UnreferencedInput => false,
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
            Self::AutoMixedColumnRoles => "DiagnosticCode::AutoMixedColumnRoles",
            Self::StackedColumnMisalignment => "DiagnosticCode::StackedColumnMisalignment",
            Self::SubtotalDoubleCount => "DiagnosticCode::SubtotalDoubleCount",
            Self::IferrorZeroInDistribution => "DiagnosticCode::IferrorZeroInDistribution",
            Self::DeadVectorExpr => "DiagnosticCode::DeadVectorExpr",
            Self::FormulaComplexity => "DiagnosticCode::FormulaComplexity",
            Self::VectorLiteralOverride => "DiagnosticCode::VectorLiteralOverride",
            Self::FormulaHardcodedLiteral => "DiagnosticCode::FormulaHardcodedLiteral",
            Self::BasisPointsRoundedZero => "DiagnosticCode::BasisPointsRoundedZero",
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
            let root_word = if self.root_error_count == 1 {
                "root"
            } else {
                "roots"
            };
            format!(
                "Status: {} | Errors: {} ({} {root_word}) | Warnings: {}",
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
                    .map(|t| format_code_span(t))
                    .collect::<Vec<_>>()
                    .join(", ");
                if item.truncated_count > 0 {
                    if !target_text.is_empty() {
                        target_text.push(' ');
                    }
                    target_text.push_str(&format!("(+{} more)", item.truncated_count));
                }
                let code_span = format_code_span(item.code.as_str());
                let action_snippet =
                    format_code_span(&format_next_action(&item.next_action, syntax));
                lines.push(format!(
                    "- [{}] {code_span} x{count_label}: {target_text} | next: {action_snippet}",
                    item.severity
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
pub(super) struct CanonicalOrder<'a> {
    sheet_idx: IndexMap<&'a str, usize>,
    table_pos: IndexMap<&'a TableId, (usize, usize)>,
    row_idx: IndexMap<&'a TableId, IndexMap<&'a RowId, usize>>,
    col_idx: IndexMap<&'a TableId, IndexMap<&'a ColId, usize>>,
}

impl<'a> CanonicalOrder<'a> {
    pub(super) fn new(model: &'a CompiledModel) -> Self {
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

    pub(super) fn cell_key(&self, cell: &CellId) -> (usize, usize, usize, usize) {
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

pub(in crate::compiler::compiled) fn validate_sheet_allowlist<'a>(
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

pub(in crate::compiler::compiled) fn validate_table_allowlist<'a>(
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

fn collect_basis_points_rounded_zero_diagnostics(
    model: &CompiledModel,
    values: ValueLookup<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let default_bps_decimals = model
        .theme
        .number_formats
        .default_decimals(FormatPreset::BasisPoints)
        .unwrap_or(0);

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
                    if cell_node.format != Some(FormatPreset::BasisPoints) {
                        continue;
                    }
                    let Some(val) = values.get(&cell_id) else {
                        continue;
                    };
                    let CellValue::Number(n) = *val else {
                        continue;
                    };
                    if !n.is_finite() || n.abs() <= BASIS_POINTS_ZERO_NOISE_EPS {
                        continue;
                    }
                    let effective_decimals = cell_node.decimals.unwrap_or(default_bps_decimals);
                    if !rounds_to_zero_under_preset(
                        n,
                        FormatPreset::BasisPoints,
                        effective_decimals,
                    ) {
                        continue;
                    }

                    let raw_val = format_number_literal(n);
                    let formatted = model.format_value(
                        val,
                        Some(FormatPreset::BasisPoints),
                        Some(effective_decimals),
                        None,
                    );
                    let physical_address = model
                        .layout_map
                        .get_cell(&cell_id)
                        .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
                        .unwrap_or_default();

                    out.push(Diagnostic {
                        code: DiagnosticCode::BasisPointsRoundedZero,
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
                            "Value {raw_val} rounds to \"{formatted}\" under unscaled basis_points format (decimals={effective_decimals}); store basis points directly, increase decimals, or use format=\"percentage\""
                        ),
                    });
                }
            }
        }
    }
}

fn collect_all_diagnostics(
    model: &CompiledModel,
    values: ValueLookup<'_>,
    registry: &FunctionRegistry,
    input_tables: Option<&IndexSet<&TableId>>,
) -> Vec<Diagnostic> {
    let order = CanonicalOrder::new(model);
    let mut diagnostics = Vec::new();

    // 1. Runtime errors (with AST error-origin tracing & explicit NA() escalation)
    for rt in error_trace::trace_runtime_errors(model, values, registry, &order) {
        diagnostics.push(error_trace::runtime_error_to_diagnostic(&rt));
    }

    // 2. Layout & print diagnostics (immutable base Pass 5 geometry)
    layout::collect_layout_diagnostics(model, &mut diagnostics);

    // 3. Formula, DAG, and table-spec diagnostics (immutable base AST/table specs)
    formula::collect_formula_diagnostics(model, &order, &mut diagnostics);

    // 4. Value-format diagnostics (active runtime values vs. resolved FormatPreset/decimals)
    collect_basis_points_rounded_zero_diagnostics(model, values, &mut diagnostics);

    // 5. Opt-in unreferenced inputs
    if let Some(input_table_set) = input_tables
        && !input_table_set.is_empty()
    {
        formula::collect_unreferenced_input_diagnostics(model, input_table_set, &mut diagnostics);
    }

    diagnostics.sort_by_key(|d| order.diagnostic_key(d));
    diagnostics
}

pub(crate) fn collect_base_diagnostics(model: &CompiledModel) -> Vec<Diagnostic> {
    collect_all_diagnostics(
        model,
        ValueLookup::Full(model.evaluated.values()),
        model.registry(),
        None,
    )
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
    registry: &FunctionRegistry,
    filter: &DiagnosticFilter,
) -> Result<Vec<Diagnostic>, InspectionError> {
    let sheet_filter = validate_sheet_allowlist(model, filter.sheets.as_deref())?;
    let table_filter = validate_table_allowlist(model, filter.tables.as_deref())?;
    let input_table_filter = validate_table_allowlist(model, filter.input_tables.as_deref())?;

    let all = collect_all_diagnostics(model, values, registry, input_table_filter.as_ref());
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
    registry: &FunctionRegistry,
    options: &CheckOptions,
) -> Result<CheckReport, InspectionError> {
    let input_table_filter = validate_table_allowlist(model, options.input_tables.as_deref())?;
    let all = collect_all_diagnostics(model, values, registry, input_table_filter.as_ref());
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
        let (root_count, affected_targets, truncated_count) =
            collect_group_targets(code, severity, group);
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

fn sample_unique_targets(targets: IndexSet<String>, limit: usize) -> (Vec<String>, usize) {
    let total_unique = targets.len();
    let sampled: Vec<String> = targets.into_iter().take(limit).collect();
    let truncated_count = total_unique.saturating_sub(sampled.len());
    (sampled, truncated_count)
}

fn sample_cell_targets_by_table<'a>(
    entries: impl IntoIterator<Item = (&'a TableId, String)>,
    limit: usize,
) -> (Vec<String>, usize) {
    let mut seen: IndexSet<String> = IndexSet::new();
    let mut buckets: IndexMap<&'a TableId, Vec<String>> = IndexMap::new();

    for (table, target) in entries {
        if seen.insert(target.clone()) {
            buckets.entry(table).or_default().push(target);
        }
    }

    let total_unique = seen.len();
    if total_unique <= limit {
        return (seen.into_iter().collect(), 0);
    }

    let mut take_counts = vec![0usize; buckets.len()];
    let mut selected = 0usize;
    let mut round = 0usize;
    while selected < limit {
        let mut progressed = false;
        for (idx, (_, bucket)) in buckets.iter().enumerate() {
            if round < bucket.len() {
                take_counts[idx] += 1;
                selected += 1;
                progressed = true;
                if selected == limit {
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
        round += 1;
    }

    let mut sampled = Vec::with_capacity(selected);
    for (bucket, take) in buckets.into_values().zip(take_counts) {
        sampled.extend(bucket.into_iter().take(take));
    }
    let truncated_count = total_unique.saturating_sub(sampled.len());
    (sampled, truncated_count)
}

fn collect_group_targets(
    code: DiagnosticCode,
    severity: DiagnosticSeverity,
    group: &[&Diagnostic],
) -> (Option<usize>, Vec<String>, usize) {
    match (code, severity) {
        (DiagnosticCode::RuntimeError, DiagnosticSeverity::Error) => {
            let mut roots = 0usize;
            let mut entries = Vec::new();
            for d in group {
                if d.origin == Some(RuntimeErrorOrigin::Root) {
                    roots += 1;
                    if let Some(coord) = &d.coordinate {
                        let table = d.table.as_ref().unwrap_or(&coord.table);
                        entries.push((table, coord.to_string()));
                    }
                }
            }
            let (sampled, truncated) = sample_cell_targets_by_table(entries, MAX_CHECK_TARGETS);
            (Some(roots), sampled, truncated)
        }
        (DiagnosticCode::RuntimeError, DiagnosticSeverity::Warning) => {
            let entries = group.iter().filter_map(|d| {
                let coord = d.coordinate.as_ref()?;
                let table = d.table.as_ref().unwrap_or(&coord.table);
                Some((table, coord.to_string()))
            });
            let (sampled, truncated) = sample_cell_targets_by_table(entries, MAX_CHECK_TARGETS);
            (Some(group.len()), sampled, truncated)
        }
        (
            DiagnosticCode::PrintLowScale
            | DiagnosticCode::PrintPageOverflow
            | DiagnosticCode::AutoMixedColumnRoles,
            DiagnosticSeverity::Error | DiagnosticSeverity::Warning,
        ) => {
            let mut targets = IndexSet::new();
            for d in group {
                if let Some(sheet) = &d.sheet {
                    targets.insert(sheet.to_string());
                }
            }
            let (sampled, truncated) = sample_unique_targets(targets, MAX_CHECK_TARGETS);
            (None, sampled, truncated)
        }
        (
            DiagnosticCode::SubtitleOverflow
            | DiagnosticCode::HeaderClip
            | DiagnosticCode::StackedColumnMisalignment
            | DiagnosticCode::DeadVectorExpr,
            DiagnosticSeverity::Error | DiagnosticSeverity::Warning,
        ) => {
            let mut targets = IndexSet::new();
            for d in group {
                if let Some(table) = &d.table {
                    targets.insert(table.to_string());
                }
            }
            let (sampled, truncated) = sample_unique_targets(targets, MAX_CHECK_TARGETS);
            (None, sampled, truncated)
        }
        (
            DiagnosticCode::GridMeasureTextInflation
            | DiagnosticCode::SubtotalDoubleCount
            | DiagnosticCode::IferrorZeroInDistribution
            | DiagnosticCode::FormulaComplexity
            | DiagnosticCode::VectorLiteralOverride
            | DiagnosticCode::FormulaHardcodedLiteral
            | DiagnosticCode::BasisPointsRoundedZero
            | DiagnosticCode::UnreferencedInput,
            DiagnosticSeverity::Error | DiagnosticSeverity::Warning,
        ) => {
            let entries = group.iter().filter_map(|d| {
                let coord = d.coordinate.as_ref()?;
                let table = d.table.as_ref().unwrap_or(&coord.table);
                Some((table, coord.to_string()))
            });
            let (sampled, truncated) = sample_cell_targets_by_table(entries, MAX_CHECK_TARGETS);
            (None, sampled, truncated)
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
        | DiagnosticCode::HeaderClip
        | DiagnosticCode::AutoMixedColumnRoles
        | DiagnosticCode::StackedColumnMisalignment => {
            let sheets: IndexSet<SheetId> = group.iter().filter_map(|d| d.sheet.clone()).collect();
            NextAction::Layout {
                sheets: sheets.into_iter().collect(),
            }
        }
        DiagnosticCode::GridMeasureTextInflation
        | DiagnosticCode::SubtotalDoubleCount
        | DiagnosticCode::IferrorZeroInDistribution
        | DiagnosticCode::DeadVectorExpr
        | DiagnosticCode::FormulaComplexity
        | DiagnosticCode::VectorLiteralOverride
        | DiagnosticCode::FormulaHardcodedLiteral
        | DiagnosticCode::BasisPointsRoundedZero => NextAction::Diagnostics {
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
