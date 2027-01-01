//! Pass 6a: Formula lowering and reference coordinate resolution.
//!
//! Transforms high-level semantic AST expressions into concrete Excel formula strings
//! with appropriate coordinate referencing (`$`), single-quoted sheet qualifiers,
//! uppercase function names, and operator precedence parenthesization.

pub mod address;
pub mod error;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

pub use error::LoweringError;

use crate::compiler::graph::error::ResolveError;
use crate::compiler::graph::resolve::{resolve_col_selector, resolve_row_selector};
use crate::compiler::ir::cell::{CellGrid, CellPayload};
use crate::compiler::ir::id::CellId;
use crate::compiler::ir::symbol::SymbolTable;
use crate::compiler::layout::LayoutMap;
use crate::expr::ast::{
    BinaryOp, BinarySide, CallArg, ColSelector, Expr, Literal, RowSelector, TableRef, UnaryOp,
    format_number_literal,
};
use crate::model::xlfn::xlfn_function_prefix;

/// Maximum UTF-16 code unit length allowed by Excel for a worksheet formula (including leading `=`
/// and Pass 6b `_xlfn.` / `_xlfn._xlws.` future-function prefixes).
pub const MAX_EXCEL_FORMULA_UTF16: usize = 8_192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormulaDialect {
    Display,
    OpenXml,
}

fn xlfn_prefix_overhead_utf16(expr: &Expr) -> usize {
    match expr {
        Expr::Literal(_) | Expr::Reference(_) => 0,
        Expr::Unary { op: _, expr } => xlfn_prefix_overhead_utf16(expr),
        Expr::Binary { op: _, left, right } => {
            xlfn_prefix_overhead_utf16(left) + xlfn_prefix_overhead_utf16(right)
        }
        Expr::FunctionCall { name, args } => {
            let mut overhead = xlfn_function_prefix(name).len();
            for arg in args {
                match arg {
                    CallArg::Expr(arg_expr) => {
                        overhead += xlfn_prefix_overhead_utf16(arg_expr);
                    }
                    CallArg::Omitted => {}
                }
            }
            overhead
        }
    }
}

/// Returns `true` if `expr` invokes any Excel 2010+ future/dynamic function requiring
/// an `_xlfn.` or `_xlfn._xlws.` OpenXML prefix.
#[must_use]
pub(crate) fn has_xlfn_future_function(expr: &Expr) -> bool {
    match expr {
        Expr::Literal(_) | Expr::Reference(_) => false,
        Expr::Unary { op: _, expr } => has_xlfn_future_function(expr),
        Expr::Binary { op: _, left, right } => {
            has_xlfn_future_function(left) || has_xlfn_future_function(right)
        }
        Expr::FunctionCall { name, args } => {
            if !xlfn_function_prefix(name).is_empty() {
                return true;
            }
            args.iter().any(|arg| match arg {
                CallArg::Expr(arg_expr) => has_xlfn_future_function(arg_expr),
                CallArg::Omitted => false,
            })
        }
    }
}

/// Deterministic map of lowered Excel formula strings indexed by [`CellId`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct LoweredFormulaMap {
    /// Lowered Excel formula strings prefixed with `=` (e.g. `"=C10-C11"`).
    pub formulas: IndexMap<CellId, String>,
}

impl LoweredFormulaMap {
    /// Creates an empty formula map.
    #[must_use]
    pub fn new() -> Self {
        Self {
            formulas: IndexMap::new(),
        }
    }

    /// Returns the lowered formula string for a cell, if present.
    #[must_use]
    pub fn get(&self, cell_id: &CellId) -> Option<&str> {
        self.formulas.get(cell_id).map(String::as_str)
    }

    /// Returns the number of lowered formula cells in the map.
    #[must_use]
    pub fn len(&self) -> usize {
        self.formulas.len()
    }

    /// Returns `true` if the map contains no lowered formulas.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.formulas.is_empty()
    }
}

/// Stateless lowering engine translating semantic AST formulas to native Excel formula strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FormulaLowerer;

impl FormulaLowerer {
    fn lower_cell_with_dialect(
        origin: &CellId,
        expr: &Expr,
        symbol_table: &SymbolTable,
        layout_map: &LayoutMap,
        dialect: FormulaDialect,
    ) -> Result<String, LoweringError> {
        let inner = lower_expr_inner(expr, origin, symbol_table, layout_map, dialect)?;
        let lowered = format!("={inner}");
        let overhead = match dialect {
            FormulaDialect::Display => xlfn_prefix_overhead_utf16(expr),
            FormulaDialect::OpenXml => 0,
        };
        if lowered.len().saturating_add(overhead) > MAX_EXCEL_FORMULA_UTF16 {
            let utf16_len = lowered.encode_utf16().count() + overhead;
            if utf16_len > MAX_EXCEL_FORMULA_UTF16 {
                return Err(LoweringError::FormulaTooLong {
                    cell: origin.clone(),
                    utf16_len,
                    max: MAX_EXCEL_FORMULA_UTF16,
                });
            }
        }
        Ok(lowered)
    }

    /// Lowers a single formula expression for a given cell into an Excel formula string prefixed with `=`.
    ///
    /// # Errors
    /// Returns [`LoweringError`] if reference resolution fails, coordinates are missing from the layout map,
    /// a syntax error occurs, or the emitted UTF-16 formula length (including leading `=` and Excel
    /// `_xlfn.` / `_xlfn._xlws.` prefixes) exceeds [`MAX_EXCEL_FORMULA_UTF16`] (`LoweringError::FormulaTooLong`).
    pub fn lower_cell(
        origin: &CellId,
        expr: &Expr,
        symbol_table: &SymbolTable,
        layout_map: &LayoutMap,
    ) -> Result<String, LoweringError> {
        Self::lower_cell_with_dialect(
            origin,
            expr,
            symbol_table,
            layout_map,
            FormulaDialect::Display,
        )
    }

    /// Lowers a single formula expression into an OpenXML formula string prefixed with `=`
    /// and explicit `_xlfn.` / `_xlfn._xlws.` prefixes on Excel 2010+ future/dynamic functions.
    ///
    /// # Errors
    /// Returns [`LoweringError`] under the exact same conditions and UTF-16 length limit as [`Self::lower_cell`].
    pub(crate) fn lower_cell_openxml(
        origin: &CellId,
        expr: &Expr,
        symbol_table: &SymbolTable,
        layout_map: &LayoutMap,
    ) -> Result<String, LoweringError> {
        Self::lower_cell_with_dialect(
            origin,
            expr,
            symbol_table,
            layout_map,
            FormulaDialect::OpenXml,
        )
    }

    /// Lowers all formula cells in the workbook grid into a deterministic [`LoweredFormulaMap`].
    ///
    /// # Errors
    /// Returns [`LoweringError`] if any formula fails to lower.
    pub fn lower_grid(
        grid: &CellGrid,
        symbol_table: &SymbolTable,
        layout_map: &LayoutMap,
    ) -> Result<LoweredFormulaMap, LoweringError> {
        let mut formulas = IndexMap::new();
        for (cell_id, cell_node) in grid.iter() {
            if let CellPayload::Formula(expr) = &cell_node.payload {
                let lowered = Self::lower_cell(cell_id, expr, symbol_table, layout_map)?;
                formulas.insert(cell_id.clone(), lowered);
            }
        }
        Ok(LoweredFormulaMap { formulas })
    }
}

/// Computes `(start_pinned, end_pinned)` as `((col, row), (col, row))` for a range slice.
///
/// Static `Key` endpoints pin their respective axis (`$`), except 1D static slices paired with
/// a single dynamic orthogonal selector:
/// - `Table[@row, "c1".."c2"]` -> `B18:C18`
/// - `Table["r1".."r2", @col]` -> `C25:C27`
fn range_pinning(row: &RowSelector, col: &ColSelector) -> ((bool, bool), (bool, bool)) {
    let (start_row_dyn, end_row_dyn) = row.dynamic_bounds();
    let (start_col_dyn, end_col_dyn) = col.dynamic_bounds();

    let static_horizontal_on_dynamic_row =
        !row.is_range() && start_row_dyn && !start_col_dyn && !end_col_dyn;
    let static_vertical_on_dynamic_col =
        !col.is_range() && start_col_dyn && !start_row_dyn && !end_row_dyn;

    if static_horizontal_on_dynamic_row || static_vertical_on_dynamic_col {
        ((false, false), (false, false))
    } else {
        (
            (!start_col_dyn, !start_row_dyn),
            (!end_col_dyn, !end_row_dyn),
        )
    }
}

/// Lowers a semantic table reference into a concrete Excel coordinate or range string.
pub fn lower_table_ref(
    origin: &CellId,
    target_ref: &TableRef,
    symbol_table: &SymbolTable,
    layout_map: &LayoutMap,
) -> Result<String, LoweringError> {
    if !symbol_table.contains_table(&origin.table) {
        return Err(ResolveError::unregistered_table(origin, origin.table.clone()).into());
    }

    let resolved_table_id = target_ref.table.resolve(&origin.table);
    let target_table = symbol_table
        .get_table(resolved_table_id)
        .ok_or_else(|| ResolveError::unknown_table(origin, resolved_table_id.clone()))?;

    let origin_coord =
        layout_map
            .cells
            .get(origin)
            .ok_or_else(|| LoweringError::MissingCellCoordinate {
                cell: origin.clone(),
            })?;
    let origin_sheet = &origin_coord.sheet;

    let rows = resolve_row_selector(origin, target_table, &target_ref.row)?;
    let cols = resolve_col_selector(origin, target_table, &target_ref.col)?;

    let first_row = rows.first().ok_or_else(|| LoweringError::EmptyRange {
        origin: origin.clone(),
        target_table: resolved_table_id.clone(),
    })?;
    let last_row = rows.last().ok_or_else(|| LoweringError::EmptyRange {
        origin: origin.clone(),
        target_table: resolved_table_id.clone(),
    })?;
    let first_col = cols.first().ok_or_else(|| LoweringError::EmptyRange {
        origin: origin.clone(),
        target_table: resolved_table_id.clone(),
    })?;
    let last_col = cols.last().ok_or_else(|| LoweringError::EmptyRange {
        origin: origin.clone(),
        target_table: resolved_table_id.clone(),
    })?;

    let is_range = target_ref.is_slice();

    let top_left_id = CellId::new(
        resolved_table_id.clone(),
        first_row.clone(),
        first_col.clone(),
    );
    let top_left_coord = layout_map
        .cells
        .get(&top_left_id)
        .ok_or(LoweringError::MissingCellCoordinate { cell: top_left_id })?;

    if is_range {
        let (start_pinned, end_pinned) = range_pinning(&target_ref.row, &target_ref.col);

        let bottom_right_id = CellId::new(
            resolved_table_id.clone(),
            last_row.clone(),
            last_col.clone(),
        );
        let bottom_right_coord =
            layout_map
                .cells
                .get(&bottom_right_id)
                .ok_or(LoweringError::MissingCellCoordinate {
                    cell: bottom_right_id,
                })?;

        Ok(address::format_range(
            &top_left_coord.sheet,
            (top_left_coord.col, top_left_coord.row),
            (bottom_right_coord.col, bottom_right_coord.row),
            start_pinned,
            end_pinned,
            origin_sheet,
        ))
    } else {
        let (start_col_dyn, _) = target_ref.col.dynamic_bounds();
        let (start_row_dyn, _) = target_ref.row.dynamic_bounds();
        let pinned = !start_col_dyn && !start_row_dyn;
        Ok(address::format_single_cell(
            &top_left_coord.sheet,
            top_left_coord.col,
            top_left_coord.row,
            pinned,
            pinned,
            origin_sheet,
        ))
    }
}

/// Recursively lowers an AST expression into a formula fragment without leading `=`.
fn lower_expr_inner(
    expr: &Expr,
    origin: &CellId,
    symbol_table: &SymbolTable,
    layout_map: &LayoutMap,
    dialect: FormulaDialect,
) -> Result<String, LoweringError> {
    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Number(n) => {
                if !n.is_finite() {
                    return Err(LoweringError::SyntaxError {
                        message: format!("invalid numeric literal '{n}' in formula"),
                    });
                }
                Ok(format_number_literal(*n))
            }
            Literal::Boolean(true) => Ok("TRUE".to_string()),
            Literal::Boolean(false) => Ok("FALSE".to_string()),
            Literal::String(s) => {
                let escaped = s.replace('"', "\"\"");
                Ok(format!("\"{escaped}\""))
            }
        },
        Expr::Reference(table_ref) => lower_table_ref(origin, table_ref, symbol_table, layout_map),
        Expr::Unary { op, expr } => {
            let inner_str = lower_expr_inner(expr, origin, symbol_table, layout_map, dialect)?;
            let formatted = format_unary_operand(expr, inner_str, *op);
            Ok(format!("{}{formatted}", op.as_str()))
        }
        Expr::Binary { op, left, right } => {
            let left_str = lower_expr_inner(left, origin, symbol_table, layout_map, dialect)?;
            let right_str = lower_expr_inner(right, origin, symbol_table, layout_map, dialect)?;

            let formatted_left = format_binary_operand(left, left_str, *op, BinarySide::Left);
            let formatted_right = format_binary_operand(right, right_str, *op, BinarySide::Right);

            Ok(format!("{formatted_left}{}{formatted_right}", op.as_str()))
        }
        Expr::FunctionCall { name, args } => {
            if matches!(args.last(), Some(CallArg::Omitted)) {
                return Err(LoweringError::SyntaxError {
                    message: format!(
                        "trailing omitted argument '_' in function call '{}'",
                        name.to_uppercase()
                    ),
                });
            }
            let mut arg_strings = Vec::with_capacity(args.len());
            for arg in args {
                let lowered = match arg {
                    CallArg::Omitted => String::new(),
                    CallArg::Expr(arg_expr) => {
                        lower_expr_inner(arg_expr, origin, symbol_table, layout_map, dialect)?
                    }
                };
                arg_strings.push(lowered);
            }
            let upper_name = name.to_uppercase();
            let prefix = match dialect {
                FormulaDialect::Display => "",
                FormulaDialect::OpenXml => xlfn_function_prefix(&upper_name),
            };
            Ok(format!("{prefix}{upper_name}({})", arg_strings.join(",")))
        }
    }
}

/// Formats an operand of a binary operation, wrapping in parentheses if precedence requires it.
///
/// Excel evaluates all binary operators left-to-right, so any right-hand binary child of equal
/// precedence (`a op1 (b op2 c)`) wraps in parentheses to preserve AST evaluation order.
fn format_binary_operand(
    child_expr: &Expr,
    child_str: String,
    parent_op: BinaryOp,
    side: BinarySide,
) -> String {
    let is_right = matches!(side, BinarySide::Right);
    let wrap = match child_expr {
        Expr::Binary { op: child_op, .. } => {
            let child_prec = child_op.precedence();
            let parent_prec = parent_op.precedence();
            if child_prec < parent_prec {
                true
            } else if child_prec == parent_prec {
                is_right || parent_op.is_right_associative() || parent_op.is_relational()
            } else {
                false
            }
        }
        Expr::Unary { op: child_op, .. } => {
            is_right || child_op.precedence() < parent_op.precedence()
        }
        Expr::Literal(Literal::Number(n)) if n.is_sign_negative() && *n != 0.0 => {
            is_right || UnaryOp::Neg.precedence() < parent_op.precedence()
        }
        Expr::Literal(Literal::Number(_) | Literal::String(_) | Literal::Boolean(_))
        | Expr::Reference(_)
        | Expr::FunctionCall { .. } => false,
    };

    if wrap {
        format!("({child_str})")
    } else {
        child_str
    }
}

/// Formats an operand of a unary operation, wrapping in parentheses if precedence requires it.
fn format_unary_operand(child_expr: &Expr, child_str: String, _parent_op: UnaryOp) -> String {
    let wrap = match child_expr {
        Expr::Binary { .. } => true,
        Expr::Literal(_) | Expr::Reference(_) | Expr::Unary { .. } | Expr::FunctionCall { .. } => {
            false
        }
    };

    if wrap {
        format!("({child_str})")
    } else {
        child_str
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read};

    use indexmap::IndexSet;

    use super::*;
    use crate::compiler::{Compiler, EmissionOptions};
    use crate::functions::FunctionRegistry;
    use crate::model::manifest::{ProjectManifest, SheetSpec};
    use crate::model::table::{CellInput, ColumnSpec, RowSpec, TableSpec};
    use crate::model::theme::ThemeSpec;

    fn must<T, E: std::fmt::Debug>(res: Result<T, E>, ctx: &str) -> T {
        match res {
            Ok(v) => v,
            Err(e) => panic!("{ctx}: {e:?}"),
        }
    }

    fn extract_sheet1_formulas(xlsx_bytes: &[u8]) -> IndexMap<String, String> {
        let mut archive = must(
            zip::ZipArchive::new(Cursor::new(xlsx_bytes)),
            "open xlsx zip",
        );
        let mut sheet_xml = String::new();
        {
            let mut file = must(
                archive.by_name("xl/worksheets/sheet1.xml"),
                "read xl/worksheets/sheet1.xml",
            );
            must(file.read_to_string(&mut sheet_xml), "read sheet1 xml");
        }
        let mut out = IndexMap::new();
        let mut rest = sheet_xml.as_str();
        while let Some(c_pos) = rest.find("<c r=\"") {
            let after_r = &rest[c_pos + 6..];
            let Some(quote_end) = after_r.find('"') else {
                break;
            };
            let cell_ref = &after_r[..quote_end];
            let Some(cell_end) = after_r.find("</c>") else {
                break;
            };
            let cell_body = &after_r[..cell_end];
            if let Some(f_start) = cell_body.find("<f")
                && let Some(gt_rel) = cell_body[f_start..].find('>')
                && let Some(f_end_rel) = cell_body[f_start + gt_rel + 1..].find("</f>")
            {
                let f_text = &cell_body[f_start + gt_rel + 1..f_start + gt_rel + 1 + f_end_rel];
                let unescaped = f_text
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&")
                    .replace("&quot;", "\"")
                    .replace("&apos;", "'");
                out.insert(cell_ref.to_string(), unescaped);
            }
            rest = &after_r[cell_end + 4..];
        }
        out
    }

    #[test]
    fn test_future_function_tables_are_sorted_unique_and_disjoint() {
        use crate::model::xlfn::{XLFN_FUTURE_FUNCTIONS, XLWS_FUTURE_FUNCTIONS};

        assert_eq!(XLFN_FUTURE_FUNCTIONS.len(), 158);
        assert_eq!(XLWS_FUTURE_FUNCTIONS.len(), 3);

        for window in XLFN_FUTURE_FUNCTIONS.windows(2) {
            assert!(
                window[0] < window[1],
                "XLFN_FUTURE_FUNCTIONS out of order: {:?} >= {:?}",
                window[0],
                window[1]
            );
        }
        for window in XLWS_FUTURE_FUNCTIONS.windows(2) {
            assert!(
                window[0] < window[1],
                "XLWS_FUTURE_FUNCTIONS out of order: {:?} >= {:?}",
                window[0],
                window[1]
            );
        }
        for &name in XLWS_FUTURE_FUNCTIONS {
            assert!(
                XLFN_FUTURE_FUNCTIONS.binary_search(&name).is_err(),
                "{name} appears in both XLFN and XLWS tables"
            );
        }
        assert_eq!(xlfn_function_prefix("xlookup").len(), 6);
        assert_eq!(xlfn_function_prefix("Stdev.S").len(), 6);
        assert_eq!(xlfn_function_prefix("filter").len(), 12);
        assert_eq!(xlfn_function_prefix("Sort").len(), 12);
        assert_eq!(xlfn_function_prefix("py").len(), 12);
        assert_eq!(xlfn_function_prefix("SUM").len(), 0);
        assert_eq!(xlfn_function_prefix("sum").len(), 0);
    }

    #[test]
    fn test_xlfn_overhead_all_45_standard_functions_matches_rust_xlsxwriter_xml() {
        // Minimal valid formula exercising every single built-in function in FunctionRegistry::standard()
        let cases: &[(&str, &str)] = &[
            ("ABS", "ABS(-1)"),
            ("AND", "AND(TRUE, FALSE)"),
            ("AVERAGE", r#"AVERAGE(T["n1".."n3", "v"])"#),
            ("CHOOSE", "CHOOSE(1, 10, 20)"),
            ("COUNT", r#"COUNT(T["n1".."n3", "v"])"#),
            ("DATE", "DATE(2025, 1, 15)"),
            ("DAY", "DAY(DATE(2025, 1, 15))"),
            ("EDATE", "EDATE(DATE(2025, 1, 15), 3)"),
            ("EOMONTH", "EOMONTH(DATE(2025, 1, 15), 1)"),
            ("EXP", "EXP(1)"),
            ("FV", "FV(0.05, 10, -100)"),
            ("IF", "IF(TRUE, 1, 2)"),
            ("IFERROR", "IFERROR(1 / 0, 0)"),
            ("INDEX", r#"INDEX(T["n1".."n3", "v"], 2)"#),
            ("IRR", r#"IRR(T["cf1".."cf3", "v"])"#),
            ("ISERROR", "ISERROR(1 / 0)"),
            ("LN", "LN(10)"),
            ("MAX", r#"MAX(T["n1".."n3", "v"])"#),
            ("MEDIAN", r#"MEDIAN(T["n1".."n3", "v"])"#),
            ("MIN", r#"MIN(T["n1".."n3", "v"])"#),
            ("MOD", "MOD(10, 3)"),
            ("MONTH", "MONTH(DATE(2025, 1, 15))"),
            ("NA", "NA()"),
            ("NORM.S.DIST", "NORM.S.DIST(0, TRUE)"),
            ("NORM.S.INV", "NORM.S.INV(0.5)"),
            ("NOT", "NOT(FALSE)"),
            ("NPER", "NPER(0.05, -100, 500)"),
            ("NPV", r#"NPV(0.1, T["n1".."n3", "v"])"#),
            ("OR", "OR(TRUE, FALSE)"),
            (
                "PERCENTILE.INC",
                r#"PERCENTILE.INC(T["n1".."n3", "v"], 0.5)"#,
            ),
            ("PMT", "PMT(0.05, 10, -1000)"),
            ("PV", "PV(0.05, 10, -100)"),
            ("RATE", "RATE(10, -100, 500)"),
            ("ROUND", "ROUND(3.14159, 2)"),
            ("ROUNDDOWN", "ROUNDDOWN(3.14159, 2)"),
            ("ROUNDUP", "ROUNDUP(3.14159, 2)"),
            ("STDEV.S", r#"STDEV.S(T["n1".."n3", "v"])"#),
            ("SUM", r#"SUM(T["n1".."n3", "v"])"#),
            (
                "SUMPRODUCT",
                r#"SUMPRODUCT(T["n1".."n3", "v"], T["n1".."n3", "v"])"#,
            ),
            ("XIRR", r#"XIRR(T["cf1".."cf3", "v"], T["d1".."d3", "v"])"#),
            (
                "XLOOKUP",
                r#"XLOOKUP(2, T["n1".."n3", "v"], T["n1".."n3", "v"])"#,
            ),
            ("XMATCH", r#"XMATCH(2, T["n1".."n3", "v"])"#),
            (
                "XNPV",
                r#"XNPV(0.1, T["cf1".."cf3", "v"], T["d1".."d3", "v"])"#,
            ),
            ("YEAR", "YEAR(DATE(2025, 1, 15))"),
            ("YEARFRAC", "YEARFRAC(DATE(2025, 1, 1), DATE(2026, 1, 1))"),
        ];

        let registry = FunctionRegistry::standard();
        let registered: IndexSet<&str> = registry.iter().map(|(n, _)| n).collect();
        let covered: IndexSet<&str> = cases.iter().map(|(n, _)| *n).collect();
        let missing: Vec<&str> = registered.difference(&covered).copied().collect();
        let extra: Vec<&str> = covered.difference(&registered).copied().collect();
        assert!(
            missing.is_empty(),
            "missing built-in functions from XML _xlfn. parity sweep: {missing:?}"
        );
        assert!(
            extra.is_empty(),
            "unregistered functions in XML _xlfn. parity sweep: {extra:?}"
        );
        assert_eq!(cases.len(), registry.len());

        let mut table = TableSpec::new("T", "All Functions");
        table.columns = vec![ColumnSpec::new("v").with_header("Val")];
        table.rows = vec![
            RowSpec::new("n1").with_cell("v", 1.0),
            RowSpec::new("n2").with_cell("v", 2.0),
            RowSpec::new("n3").with_cell("v", 3.0),
            RowSpec::new("cf1").with_cell("v", -100.0),
            RowSpec::new("cf2").with_cell("v", 60.0),
            RowSpec::new("cf3").with_cell("v", 70.0),
            RowSpec::new("d1").with_cell("v", 45_658.0),
            RowSpec::new("d2").with_cell("v", 46_023.0),
            RowSpec::new("d3").with_cell("v", 46_388.0),
        ];

        for (idx, (_, formula)) in cases.iter().enumerate() {
            table.rows.push(
                RowSpec::new(format!("fn_{idx}")).with_cell("v", CellInput::formula(*formula)),
            );
        }

        let manifest = ProjectManifest {
            model_name: "AllBuiltinsParity".to_string(),
            theme: ThemeSpec::default(),
            sheets: vec![SheetSpec {
                name: "Sheet1".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands(["T"]),
            }],
        };

        let compiled = must(
            Compiler::compile(&manifest, &[table]),
            "compile all builtins",
        );
        let xlsx = must(
            compiled.emit_workbook(&EmissionOptions::default()),
            "emit all builtins xlsx",
        );
        let xml_formulas = extract_sheet1_formulas(&xlsx);

        let mut prefixed_builtins = Vec::new();
        for (idx, (fn_name, _)) in cases.iter().enumerate() {
            let cell_id = CellId::new("T", format!("fn_{idx}"), "v");
            let Some(cell_node) = compiled.grid.get(&cell_id) else {
                panic!("missing cell {cell_id}");
            };
            let CellPayload::Formula(expr) = &cell_node.payload else {
                panic!("expected formula in {cell_id}");
            };
            let Some(lowered) = compiled.lowered_map.get(&cell_id) else {
                panic!("missing lowered formula for {cell_id}");
            };
            assert!(
                !lowered.contains("_xlfn."),
                "LoweredFormulaMap must stay clean for {fn_name}: {lowered}"
            );
            let Some(phys) = compiled.layout_map.get_cell(&cell_id) else {
                panic!("missing layout coord for {cell_id}");
            };
            let a1 = must(
                crate::compiler::layout::coordinate_to_a1(phys.col, phys.row),
                "a1 coord",
            );
            let Some(emitted_xml_f) = xml_formulas.get(&a1) else {
                panic!("missing <f> tag for {fn_name} at {a1}");
            };

            let clean_without_eq = lowered.strip_prefix('=').unwrap_or(lowered);
            let expected_overhead = xlfn_prefix_overhead_utf16(expr);
            let actual_overhead = emitted_xml_f
                .encode_utf16()
                .count()
                .saturating_sub(clean_without_eq.encode_utf16().count());
            assert_eq!(
                expected_overhead, actual_overhead,
                "Pass 6a _xlfn. overhead mismatch for {fn_name}: lowered={lowered}, xml={emitted_xml_f}"
            );
            if actual_overhead > 0 {
                prefixed_builtins.push(*fn_name);
            }
        }
        assert_eq!(
            prefixed_builtins,
            vec![
                "NORM.S.DIST",
                "NORM.S.INV",
                "PERCENTILE.INC",
                "STDEV.S",
                "XLOOKUP",
                "XMATCH",
            ]
        );
    }

    #[test]
    fn test_has_xlfn_future_function_and_openxml_length_boundary_parity() {
        let non_future = must(
            Expr::parse(r#"IF(T["s", "v"] = "_xlfn.", 1, 2)"#),
            "parse non-future",
        );
        assert!(!has_xlfn_future_function(&non_future));

        let with_xlookup = must(
            Expr::parse(
                r#"IF(TRUE, XLOOKUP("_xlfn.", T["r1".."r2", "v"], T["r1".."r2", "v"]), 0)"#,
            ),
            "parse xlookup",
        );
        assert!(has_xlfn_future_function(&with_xlookup));

        let with_xlws = must(Expr::parse("FILTER(1, 2)"), "parse filter");
        assert!(has_xlfn_future_function(&with_xlws));

        // Verify lower_cell and lower_cell_openxml enforce the exact same MAX_EXCEL_FORMULA_UTF16 boundary
        let mut table = TableSpec::new("T", "Boundary");
        table.columns = vec![ColumnSpec::new("v").with_header("V")];
        table.rows = vec![
            RowSpec::new("r1").with_cell("v", 1.0),
            RowSpec::new("r2").with_cell("v", 2.0),
        ];
        let manifest = ProjectManifest {
            model_name: "LoweringBoundary".to_string(),
            theme: ThemeSpec::default(),
            sheets: vec![SheetSpec {
                name: "S".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands(["T"]),
            }],
        };
        let compiled = must(Compiler::compile(&manifest, &[table]), "compile base");
        let origin = CellId::new("T", "r1", "v");

        // Build a shallow `SUM(FN(T["r1","v"]), IF("a..."="a...",1,0), ...)` hitting exact
        // OpenXML UTF-16 lengths 8,192 (succeeds) and 8,193 (fails) for both dialects.
        let build_shallow_formula = |fn_name: &str, target_openxml_utf16: usize| -> Expr {
            let chunk = format!(r#"IF("{s}"="{s}",1,0)"#, s = "a".repeat(200));
            let mut args = vec![format!(r#"{fn_name}(T["r1", "v"])"#)];
            let mut cur_len = must(
                FormulaLowerer::lower_cell_openxml(
                    &origin,
                    &must(Expr::parse(&format!("SUM({})", args.join(","))), "parse"),
                    &compiled.symbol_table,
                    &compiled.layout_map,
                ),
                "lower initial",
            )
            .encode_utf16()
            .count();

            while cur_len + 1 + chunk.len() + 20 < target_openxml_utf16 {
                args.push(chunk.clone());
                cur_len += 1 + chunk.len();
            }

            // Final exact padding arg: `,IF("<pad>"="",1,0)` has length `14 + pad_len`
            let remaining = target_openxml_utf16 - cur_len;
            let pad_len = remaining - 14;
            args.push(format!(r#"IF("{}"="",1,0)"#, "b".repeat(pad_len)));
            must(
                Expr::parse(&format!("SUM({})", args.join(","))),
                "parse boundary expr",
            )
        };

        for fn_name in ["STDEV.S", "FILTER"] {
            let exact_expr = build_shallow_formula(fn_name, MAX_EXCEL_FORMULA_UTF16);
            let display_str = must(
                FormulaLowerer::lower_cell(
                    &origin,
                    &exact_expr,
                    &compiled.symbol_table,
                    &compiled.layout_map,
                ),
                "exact 8192 display must succeed",
            );
            let openxml_str = must(
                FormulaLowerer::lower_cell_openxml(
                    &origin,
                    &exact_expr,
                    &compiled.symbol_table,
                    &compiled.layout_map,
                ),
                "exact 8192 openxml must succeed",
            );
            assert!(!display_str.contains("_xlfn."));
            assert!(openxml_str.contains("_xlfn."));
            assert_eq!(openxml_str.encode_utf16().count(), MAX_EXCEL_FORMULA_UTF16);
            assert_eq!(
                display_str.encode_utf16().count() + xlfn_prefix_overhead_utf16(&exact_expr),
                openxml_str.encode_utf16().count()
            );

            let over_expr = build_shallow_formula(fn_name, MAX_EXCEL_FORMULA_UTF16 + 1);
            let disp_res = FormulaLowerer::lower_cell(
                &origin,
                &over_expr,
                &compiled.symbol_table,
                &compiled.layout_map,
            );
            let xml_res = FormulaLowerer::lower_cell_openxml(
                &origin,
                &over_expr,
                &compiled.symbol_table,
                &compiled.layout_map,
            );
            assert!(matches!(
                disp_res,
                Err(LoweringError::FormulaTooLong {
                    utf16_len: 8193,
                    max: 8192,
                    ..
                })
            ));
            assert!(matches!(
                xml_res,
                Err(LoweringError::FormulaTooLong {
                    utf16_len: 8193,
                    max: 8192,
                    ..
                })
            ));
        }
    }
}
