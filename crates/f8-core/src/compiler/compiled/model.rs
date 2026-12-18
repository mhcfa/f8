//! Data contracts for compiled model inspection and auditing.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::compiler::compiled::diagnostics::{DiagnosticCode, RuntimeErrorOrigin};
use crate::compiler::ir::id::CellId;
use crate::model::format::{CurrencyCode, FormatPreset, SemanticStyle, Shade};
use crate::model::id::{ColId, RowId, SheetId, TableId};
use crate::model::theme::FormatDefaults;
use crate::value::{CellValue, ExcelError};

/// High-level model summary and hierarchical statistics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSummary {
    /// Model name declared in project manifest.
    pub model_name: String,
    /// Active theme identifier.
    pub theme_name: String,
    /// Ordered list of worksheet summaries.
    pub sheets: Vec<SheetSummary>,
    /// Total number of sheets.
    pub total_sheets: usize,
    /// Total number of tables across all sheets.
    pub total_tables: usize,
    /// Total number of cells across all tables.
    pub total_cells: usize,
    /// Total number of non-null literal input cells in measure columns.
    pub total_measure_inputs: usize,
    /// Total number of formula calculation cells (including 0D descriptor formulas).
    pub total_formula_cells: usize,
    /// Total number of non-null literal cells in descriptor columns.
    pub total_descriptor_cells: usize,
    /// Total number of explicit null/empty cells across all columns.
    pub total_empty_cells: usize,
    /// Total number of error-severity diagnostics across the model.
    pub error_count: usize,
    /// Total number of root error-severity runtime errors across the model.
    pub root_error_count: usize,
    /// Total number of warning-severity diagnostics across the model (excluding opt-in `UNREFERENCED_INPUT`).
    pub warning_count: usize,
    /// Sparse diagnostic counts by code (non-zero codes only, in `DiagnosticCode` discriminant order).
    pub diagnostics_by_code: IndexMap<DiagnosticCode, usize>,
}

/// Sheet-level summary of contained tables and cell counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetSummary {
    /// Worksheet identifier.
    pub name: SheetId,
    /// Ordered list of tables placed on this worksheet.
    pub tables: Vec<TableSummary>,
    /// Total number of cells on this worksheet.
    pub total_cells: usize,
}

/// Table-level summary of dimensions and disjoint cell classifications.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableSummary {
    /// Table programmatic identifier.
    pub id: TableId,
    /// Human-readable display title.
    pub title: String,
    /// Declared row count.
    pub row_count: usize,
    /// Declared column count.
    pub col_count: usize,
    /// Total cell count in table (`R x C`).
    pub cell_count: usize,
    /// Number of non-null literal input cells in measure columns.
    pub measure_inputs: usize,
    /// Number of formula calculation cells (including 0D descriptor formulas).
    pub formula_cells: usize,
    /// Number of non-null literal cells in descriptor columns.
    pub descriptor_cells: usize,
    /// Number of explicit null/empty cells across all columns.
    pub empty_cells: usize,
}

/// Comprehensive inspection record for an individual cell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellInspection {
    /// Coordinate identifier `(TableId, RowId, ColId)`.
    pub coordinate: CellId,
    /// Parent worksheet identifier.
    pub sheet: SheetId,
    /// Canonical Excel sheet address (e.g. `"'Financials'!C18"`).
    pub physical_address: String,
    /// Topologically evaluated runtime value.
    pub evaluated_value: CellValue,
    /// Pre-formatted runtime value string (e.g. `"$115.0"`, `"15.0%"`).
    #[serde(default)]
    pub formatted_value: Option<String>,
    /// Formatting preset if assigned.
    pub format: Option<FormatPreset>,
    /// Display precision override if specified.
    pub decimals: Option<u32>,
    /// Currency code if assigned.
    pub currency: Option<CurrencyCode>,
    /// Visual highlight emphasis flag.
    pub is_highlight: bool,
    /// Semantic background shade if assigned.
    pub shade: Option<Shade>,
    /// Descriptor text indentation level.
    pub indent: u8,
    /// `true` if this cell is calculated by formula, `false` if constant literal.
    pub is_formula: bool,
    /// Source DSL formula expression string if this is a formula cell.
    pub formula_expr: Option<String>,
    /// Lowered concrete Excel formula string (prefixed with `=`) if applicable.
    pub excel_formula: Option<String>,
    /// Audit note if attached.
    pub note: Option<String>,
    /// Direct incoming precedent cell coordinates and evaluated values.
    pub precedents: Vec<CellNeighborInspection>,
    /// Direct outgoing dependent cell coordinates and evaluated values.
    pub dependents: Vec<CellNeighborInspection>,
}

/// Direct neighbor cell inspection (precedent or dependent) within a cell audit card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellNeighborInspection {
    /// Coordinate identifier `(TableId, RowId, ColId)`.
    pub cell_id: CellId,
    /// Canonical Excel sheet address (e.g. `"'Financials'!C14"`).
    pub sheet_address: String,
    /// Evaluated runtime value if available.
    pub value: Option<CellValue>,
    /// Pre-formatted runtime value string (e.g. `"$115.0"`, `"15.0%"`).
    pub formatted_value: Option<String>,
}

/// 2D tabular inspection record for an entire table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableInspection {
    /// Table programmatic identifier.
    pub table_id: TableId,
    /// Table display title.
    pub title: String,
    /// Table display subtitle lines.
    pub subtitles: Vec<String>,
    /// Worksheet containing this table.
    pub sheet: SheetId,
    /// Theme default fractional precision per numeric preset family.
    #[serde(default)]
    pub format_defaults: FormatDefaults,
    /// Declared columns with header label tiers.
    pub columns: Vec<ColumnInspection>,
    /// Declared rows with line item descriptors and indentations.
    pub rows: Vec<RowInspection>,
    /// 2D cell records indexed by coordinate.
    #[serde(
        serialize_with = "serialize_cells_map",
        deserialize_with = "deserialize_cells_map"
    )]
    pub cells: IndexMap<CellId, TableCellInfo>,
}

fn serialize_cells_map<S>(
    cells: &IndexMap<CellId, TableCellInfo>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    use serde::ser::SerializeMap;
    let mut map = serializer.serialize_map(Some(cells.len()))?;
    for (k, v) in cells {
        map.serialize_entry(&k.to_string(), v)?;
    }
    map.end()
}

fn deserialize_cells_map<'de, D>(
    deserializer: D,
) -> Result<IndexMap<CellId, TableCellInfo>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct CellsMapVisitor;

    impl<'de> serde::de::Visitor<'de> for CellsMapVisitor {
        type Value = IndexMap<CellId, TableCellInfo>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map of canonical CellId keys to TableCellInfo values")
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            let mut cells = IndexMap::with_capacity(map.size_hint().unwrap_or(0));
            while let Some((key, val)) = map.next_entry::<String, TableCellInfo>()? {
                let Some((table, row, col)) = crate::expr::parser::parse_canonical_coordinate(&key)
                else {
                    return Err(serde::de::Error::custom(format!(
                        "Invalid CellId key: {key}"
                    )));
                };
                let cell_id = CellId::new(table, row, col);
                if cells.contains_key(&cell_id) {
                    return Err(serde::de::Error::custom(format!(
                        "Duplicate CellId key: {cell_id}"
                    )));
                }
                cells.insert(cell_id, val);
            }
            Ok(cells)
        }
    }

    deserializer.deserialize_map(CellsMapVisitor)
}

/// Column inspection metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnInspection {
    /// Column identifier if this is a data column.
    pub id: Option<ColId>,
    /// Horizontal spanning group banner label if declared.
    pub group: Option<String>,
    /// Per-column stacked header labels.
    pub headers: Vec<String>,
    /// `true` if this column is a blank spacing gutter.
    pub is_gutter: bool,
    /// `true` if this column is a descriptor axis (carrying row/item labels).
    pub is_descriptor: bool,
    /// Structural presentation style if this is a data column.
    pub style: Option<SemanticStyle>,
    /// Semantic background shade if this is a data column.
    pub shade: Option<Shade>,
}

/// Row inspection metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RowInspection {
    /// Row identifier if this is a calculable data row.
    pub id: Option<RowId>,
    /// Title banner if this is a section header row.
    pub section_title: Option<String>,
    /// `true` if this row is a visual section header.
    pub is_section_header: bool,
    /// `true` if this row is a blank spacing gutter.
    pub is_gutter: bool,
    /// Typography indentation level.
    pub indent: u8,
    /// Structural presentation style if this is a calculable data row.
    pub style: Option<SemanticStyle>,
    /// Semantic background shade if this is a calculable data row.
    pub shade: Option<Shade>,
    /// Audit note attached to a section header row, if present.
    #[serde(default)]
    pub note: Option<String>,
}

/// Cell-level audit information within a table inspection view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableCellInfo {
    /// Programmatic row identifier.
    pub row: RowId,
    /// Programmatic column identifier.
    pub col: ColId,
    /// Evaluated cell value.
    pub value: CellValue,
    /// Pre-formatted runtime value string according to cell format preset, currency, and decimals.
    pub formatted_value: Option<String>,
    /// `true` if calculated by formula.
    pub is_formula: bool,
    /// High-level formula expression string if applicable.
    pub formula_expr: Option<String>,
    /// Lowered Excel formula string if applicable.
    pub excel_formula: Option<String>,
    /// Physical cell address on sheet (e.g. `"C14"`).
    pub physical_a1: String,
    /// Formatting preset if assigned.
    pub format: Option<FormatPreset>,
    /// Display precision override if specified.
    pub decimals: Option<u32>,
    /// Currency code if assigned.
    pub currency: Option<CurrencyCode>,
    /// Audit note attached to this cell, if present.
    #[serde(default)]
    pub note: Option<String>,
}

/// Reason a [`DependencyNode`]'s children were not expanded further.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyTruncation {
    /// Node was fully expanded (or is a leaf with no further neighbors).
    #[default]
    None,
    /// Node was already expanded earlier in traversal.
    AlreadyExpanded,
    /// Traversal reached `max_depth` while this node still has unreached neighbors.
    MaxDepth,
}

/// Output structure format for [`CompiledModel::precedents_of`] and [`CompiledModel::dependents_of`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyTraceFormat {
    /// Hierarchical DFS tree with nested `children`.
    #[default]
    Tree,
    /// Deduplicated flat BFS list with `children: []` and 1-indexed hop `depth`.
    Flat,
}

/// Query options for [`CompiledModel::precedents_of`] and [`CompiledModel::dependents_of`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DependencyTraceOptions {
    /// Whether to traverse transitively (`None` defaults to depth 1 unless `max_depth` is set).
    pub recursive: Option<bool>,
    /// Optional positive maximum hop depth (`>= 1`).
    pub max_depth: Option<usize>,
    /// Output representation (`tree` or `flat`).
    pub format: DependencyTraceFormat,
}

/// Hierarchical dependency or blast-radius calculation tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DependencyTree {
    /// Target root cell for which the tree was queried.
    pub root: CellId,
    /// Number of immediate direct child nodes.
    pub direct_count: usize,
    /// Total count of unique transitively reachable cell nodes in the full DAG (excluding `root`).
    pub transitive_count: usize,
    /// Hierarchical tree nodes or flat BFS nodes representing incoming or outgoing calculation paths.
    pub nodes: Vec<DependencyNode>,
}

/// A node within a hierarchical or flat dependency / blast-radius trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DependencyNode {
    /// Coordinate identifier of this cell.
    pub cell_id: CellId,
    /// Canonical Excel sheet address (e.g. `"'Financials'!C14"`).
    pub sheet_address: String,
    /// Evaluated runtime value.
    pub value: Option<CellValue>,
    /// Pre-formatted runtime value string (e.g. `"$182.4"`, `"15.0%"`).
    #[serde(default)]
    pub formatted_value: Option<String>,
    /// Source DSL formula expression string if this is a formula cell.
    #[serde(default)]
    pub formula_expr: Option<String>,
    /// Lowered Excel formula string if applicable.
    pub excel_formula: Option<String>,
    /// 1-indexed hop distance from the queried `root` cell.
    pub depth: usize,
    /// Truncation status explaining why `children` were not expanded further.
    #[serde(default)]
    pub truncation: DependencyTruncation,
    /// Nested child calculation nodes (always empty in `flat` format).
    pub children: Vec<DependencyNode>,
}

/// Structural classification of a cell within a physical worksheet layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetCellKind {
    /// Blank or unused cell within the sheet bounding box.
    Empty,
    /// Table title banner cell.
    TableTitle,
    /// Table subtitle banner cell.
    TableSubtitle,
    /// Multi-tier column header cell.
    ColumnHeader,
    /// Structural section header row cell.
    SectionHeader,
    /// Explicit spacing gutter cell.
    Gutter,
    /// Calculable data or literal input cell.
    Data,
    /// Physical overflow runway cell owned by a spanned descriptor column.
    Overflow,
}

/// Inspection record for a discrete physical cell on a worksheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetCellInspection {
    /// 0-indexed column index on worksheet.
    pub physical_col: u32,
    /// Canonical Excel cell address (e.g. `"C7"`).
    pub physical_a1: String,
    /// Programmatic table identifier if cell belongs to a table.
    pub table_id: Option<TableId>,
    /// Programmatic row identifier if this is a data cell.
    pub row_id: Option<RowId>,
    /// Programmatic column identifier if this is a data cell.
    pub col_id: Option<ColId>,
    /// Cell structural classification.
    pub kind: SheetCellKind,
    /// `true` if this cell is on a descriptor column axis (carrying row/item labels).
    pub is_descriptor: bool,
    /// Evaluated runtime value.
    pub value: CellValue,
    /// Formatted display string if applicable.
    pub formatted_value: Option<String>,
    /// High-level formula expression string if applicable.
    pub formula_expr: Option<String>,
    /// Lowered concrete Excel formula string if applicable.
    pub excel_formula: Option<String>,
}

/// Physical row record containing all cells across sheet columns within bounding box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetRowInspection {
    /// 0-indexed row index on worksheet.
    pub physical_row: u32,
    /// 1-indexed Excel row number (e.g. 7).
    pub excel_row: u32,
    /// Cells spanning active sheet columns.
    pub cells: Vec<SheetCellInspection>,
}

/// Comprehensive physical grid inspection for an entire worksheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetInspection {
    /// Worksheet programmatic identifier.
    pub sheet_id: SheetId,
    /// Worksheet display name.
    pub title: String,
    /// Ordered list of table identifiers placed on this worksheet.
    pub tables: Vec<TableId>,
    /// Minimum column index in sheet bounding box (0-indexed).
    pub min_col: u32,
    /// Maximum column index in sheet bounding box (0-indexed).
    pub max_col: u32,
    /// Minimum row index in sheet bounding box (0-indexed).
    pub min_row: u32,
    /// Maximum row index in sheet bounding box (0-indexed).
    pub max_row: u32,
    /// Sheet-wide column widths (0-indexed col -> character widths).
    pub col_widths: IndexMap<u32, f64>,
    /// Physical row records spanning active rows.
    pub rows: Vec<SheetRowInspection>,
}

fn serialize_excel_error_code<S>(err: &ExcelError, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(err.as_str())
}

fn deserialize_excel_error_code<'de, D>(deserializer: D) -> Result<ExcelError, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let code = String::deserialize(deserializer)?;
    ExcelError::from_code(&code)
        .ok_or_else(|| serde::de::Error::custom(format!("Unknown Excel error code '{code}'")))
}

/// Runtime Excel error record discovered during workbook evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellError {
    /// Coordinate identifier `(TableId, RowId, ColId)`.
    pub coordinate: CellId,
    /// Parent worksheet identifier.
    pub sheet: SheetId,
    /// Canonical sheet-qualified Excel cell address (e.g. `"'Financials'!C14"`).
    pub physical_address: String,
    /// Evaluated Excel domain error code.
    #[serde(
        serialize_with = "serialize_excel_error_code",
        deserialize_with = "deserialize_excel_error_code"
    )]
    pub error: ExcelError,
    /// Whether this cell is an original error root or a downstream propagated cascade.
    pub origin: RuntimeErrorOrigin,
    /// Deduplicated canonical-ordered root cell coordinates for propagated errors (empty for roots).
    #[serde(default)]
    pub root_causes: Vec<CellId>,
    /// Source DSL formula expression string if this is a formula cell.
    pub formula_expr: Option<String>,
    /// Lowered concrete Excel formula string (prefixed with `=`) if applicable.
    pub excel_formula: Option<String>,
}

const fn default_true() -> bool {
    true
}

/// Detail granularity for whole-workbook Markdown rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelMarkdownDetail {
    /// Render full compact GitHub-Flavored Markdown value tables for every included table.
    #[default]
    Values,
    /// Render compact coordinate-index catalog (`Columns:` and `Rows:`) with zero evaluated measure values.
    Index,
    /// Render compact 2D worksheet layout map showing geometry, column widths, bands, lanes, and table bounds.
    Layout,
}

/// Configuration options for [`CompiledModel::to_markdown`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelMarkdownOptions {
    /// Detail granularity (`values`, `index`, or `layout`).
    #[serde(default)]
    pub detail: ModelMarkdownDetail,
    /// Optional sheet allowlist (union with `tables` when both are provided).
    #[serde(default)]
    pub sheets: Option<Vec<SheetId>>,
    /// Optional table allowlist (union with `sheets` when both are provided).
    #[serde(default)]
    pub tables: Option<Vec<TableId>>,
    /// Whether to annotate inline `[col_id]` / `[row_id]` tags in `values` mode (ignored in `index` and `layout` modes).
    #[serde(default = "default_true")]
    pub show_ids: bool,
}

impl Default for ModelMarkdownOptions {
    fn default() -> Self {
        Self {
            detail: ModelMarkdownDetail::Values,
            sheets: None,
            tables: None,
            show_ids: true,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
mod tests {
    use super::*;

    fn sample_cell_json(row: &str, col: &str, val: f64) -> String {
        serde_json::to_string(&TableCellInfo {
            row: RowId::from(row),
            col: ColId::from(col),
            value: CellValue::Number(val),
            formatted_value: None,
            is_formula: false,
            formula_expr: None,
            excel_formula: None,
            physical_a1: "B4".to_string(),
            format: None,
            decimals: None,
            currency: None,
            note: None,
        })
        .unwrap()
    }

    fn table_inspection_json(cells_body: &str) -> String {
        format!(
            r#"{{
                "table_id": "T1",
                "title": "Table 1",
                "subtitles": [],
                "sheet": "S1",
                "columns": [],
                "rows": [],
                "cells": {{{cells_body}}}
            }}"#
        )
    }

    #[test]
    fn test_deserialize_cells_map_accepts_valid_canonical_keys_with_escapes() {
        let row_key = r#"row", "y"#;
        let col_key = r#"C:\ops\"item""#;
        let expected_id = CellId::new("T1", row_key, col_key);
        let json_key = serde_json::to_string(&expected_id.to_string()).unwrap();
        let cell_json = sample_cell_json(row_key, col_key, 42.0);
        let payload = table_inspection_json(&format!("{json_key}: {cell_json}"));

        let parsed: TableInspection =
            serde_json::from_str(&payload).expect("valid canonical CellId key must deserialize");
        assert_eq!(parsed.cells.len(), 1);
        assert_eq!(
            parsed.cells.get(&expected_id).unwrap().value,
            CellValue::Number(42.0)
        );
    }

    #[test]
    fn test_deserialize_cells_map_rejects_shorthand_parens_and_outer_whitespace() {
        let cell_json = sample_cell_json("r1", "c1", 1.0);
        for bad_key in [
            "T1[r1, c1]",
            "T1['r1', 'c1']",
            "'T1'[r1, c1]",
            "\"T1\"[\"r1\", \"c1\"]",
            "(T1[\"r1\", \"c1\"])",
            "((T1[\"r1\", \"c1\"]))",
            " T1[\"r1\", \"c1\"] ",
            "\tT1[\"r1\", \"c1\"]",
            "T1[\"r1\", \"c1\"]\n",
            "T1[\"\", \"c1\"]",
            "T1[\"   \", \"c1\"]",
        ] {
            let json_key = serde_json::to_string(bad_key).unwrap();
            let payload = table_inspection_json(&format!("{json_key}: {cell_json}"));
            let err = serde_json::from_str::<TableInspection>(&payload)
                .expect_err(&format!("must reject non-canonical key {bad_key:?}"));
            assert!(
                err.to_string().contains("Invalid CellId key"),
                "unexpected error for {bad_key:?}: {err}"
            );
        }
    }

    #[test]
    fn test_deserialize_cells_map_rejects_duplicate_canonical_keys() {
        let cell1 = sample_cell_json("r1", "c1", 1.0);
        let cell2 = sample_cell_json("r1", "c1", 2.0);

        // Exact duplicate JSON key
        let exact_dup_key = serde_json::to_string("T1[\"r1\", \"c1\"]").unwrap();
        let exact_payload = table_inspection_json(&format!(
            "{exact_dup_key}: {cell1}, {exact_dup_key}: {cell2}"
        ));
        let exact_err = serde_json::from_str::<TableInspection>(&exact_payload)
            .expect_err("must reject duplicate exact canonical keys");
        assert!(
            exact_err.to_string().contains("Duplicate CellId key"),
            "unexpected exact-dup error: {exact_err}"
        );

        // Spacing-variant duplicate canonical key
        let compact_key = serde_json::to_string("T1[\"r1\",\"c1\"]").unwrap();
        let variant_payload =
            table_inspection_json(&format!("{exact_dup_key}: {cell1}, {compact_key}: {cell2}"));
        let variant_err = serde_json::from_str::<TableInspection>(&variant_payload)
            .expect_err("must reject duplicate equivalent canonical keys");
        assert!(
            variant_err.to_string().contains("Duplicate CellId key"),
            "unexpected variant-dup error: {variant_err}"
        );
    }
}
