//! Formula AST, DAG, and table-spec static diagnostics.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};

use crate::compiler::compiled::CompiledModel;
use crate::compiler::compiled::error::InspectionError;
use crate::compiler::graph::{collect_references, resolve_table_ref};
use crate::compiler::ir::cell::{CellGrid, CellPayload};
use crate::compiler::ir::id::CellId;
use crate::compiler::lowering::address::format_sheet_address;
use crate::expr::ast::{
    BinaryOp, CallArg, ColSelector, Expr, Literal, RowSelector, TableRef, UnaryOp,
    format_number_literal,
};
use crate::model::format::SemanticStyle;
use crate::model::id::{ColId, SheetId, TableId};
use crate::model::table::{
    AxisRole, CellInput, ColumnSpec, DataColumnSpec, DataRowSpec, RowSpec, TableSpec, ValueLiteral,
};

use super::{
    CanonicalOrder, Diagnostic, DiagnosticCode, DiagnosticSeverity, validate_sheet_allowlist,
    validate_table_allowlist,
};

/// Maximum syntactic AST `Expr::Reference` count before `FORMULA_COMPLEXITY` fires.
pub const FORMULA_COMPLEXITY_MAX_REFS: usize = 20;

/// Maximum lowered Excel formula length (including leading `=`, in UTF-16 code units)
/// before `FORMULA_COMPLEXITY` fires.
pub const FORMULA_COMPLEXITY_MAX_UTF16: usize = 500;

/// Maximum distinct boundary cells tracked per memoized node during subtotal expansion.
const SUBTOTAL_BOUNDARY_CAP: usize = 512;

pub(super) fn collect_formula_diagnostics(
    model: &CompiledModel,
    order: &CanonicalOrder<'_>,
    out: &mut Vec<Diagnostic>,
) {
    collect_subtotal_double_count_diagnostics(model, order, out);
    collect_iferror_zero_in_distribution_diagnostics(model, order, out);
    collect_dead_vector_expr_diagnostics(model, out);
    collect_formula_complexity_diagnostics(model, out);
    collect_vector_literal_override_diagnostics(model, out);
    collect_formula_hardcoded_literal_diagnostics(model, out);
}

// ---------------------------------------------------------------------------
// SUBTOTAL_DOUBLE_COUNT
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct DirectLinearTerm {
    coeff: i64,
    is_temporal: bool,
    overflowed: bool,
}

#[derive(Debug, Clone)]
struct DirectLinear {
    terms: IndexMap<CellId, DirectLinearTerm>,
    uses_sum: bool,
}

#[derive(Debug, Clone, Copy)]
struct BoundaryEntry {
    coeff: i64,
    all_temporal: bool,
    overflowed: bool,
}

#[derive(Debug, Clone)]
struct BoundaryExpansion {
    entries: IndexMap<CellId, BoundaryEntry>,
    truncated: bool,
}

fn is_null_literal_cell(grid: &CellGrid, cell_id: &CellId) -> bool {
    match grid.get(cell_id) {
        Some(node) => match &node.payload {
            CellPayload::Literal(ValueLiteral::Null) => true,
            CellPayload::Literal(
                ValueLiteral::Number(_) | ValueLiteral::String(_) | ValueLiteral::Boolean(_),
            )
            | CellPayload::Formula(_) => false,
        },
        None => false,
    }
}

const fn is_summary_semantic_style(style: SemanticStyle) -> bool {
    match style {
        SemanticStyle::Subtotal | SemanticStyle::Total => true,
        SemanticStyle::Data | SemanticStyle::Bold => false,
    }
}

fn is_summary_cell(grid: &CellGrid, cell_id: &CellId) -> bool {
    match grid.get(cell_id) {
        Some(node) => {
            is_summary_semantic_style(node.horizontal) || is_summary_semantic_style(node.vertical)
        }
        None => false,
    }
}

fn is_temporal_single_ref(origin: &CellId, table_ref: &TableRef, target: &CellId) -> bool {
    if table_ref.is_slice() {
        return false;
    }
    let col_offset = match &table_ref.col {
        ColSelector::Offset(_) => true,
        ColSelector::Active | ColSelector::Key(_) | ColSelector::Range(_, _) => false,
    };
    if col_offset {
        return true;
    }
    let row_offset = match &table_ref.row {
        RowSelector::Offset(_) => true,
        RowSelector::Active | RowSelector::Key(_) | RowSelector::Range(_, _) => false,
    };
    row_offset && target.table == origin.table && target.col == origin.col
}

fn add_direct_linear_term(
    terms: &mut IndexMap<CellId, DirectLinearTerm>,
    target: CellId,
    delta: i64,
    is_temporal: bool,
) {
    match terms.get_mut(&target) {
        Some(existing) => {
            existing.is_temporal &= is_temporal;
            if !existing.overflowed {
                match existing.coeff.checked_add(delta) {
                    Some(sum) => existing.coeff = sum,
                    None => {
                        existing.overflowed = true;
                        existing.coeff = if delta >= 0 { i64::MAX } else { i64::MIN };
                    }
                }
            }
        }
        None => {
            terms.insert(
                target,
                DirectLinearTerm {
                    coeff: delta,
                    is_temporal,
                    overflowed: false,
                },
            );
        }
    }
}

fn extract_direct_linear_inner(
    expr: &Expr,
    origin: &CellId,
    sign: i64,
    model: &CompiledModel,
    terms: &mut IndexMap<CellId, DirectLinearTerm>,
    uses_sum: &mut bool,
) -> bool {
    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Number(n) => *n == 0.0,
            Literal::String(_) | Literal::Boolean(_) => false,
        },
        Expr::Reference(table_ref) => {
            if table_ref.is_slice() {
                return false;
            }
            let Ok(slice) = resolve_table_ref(origin, table_ref, &model.symbol_table) else {
                return false;
            };
            if slice.cells.len() != 1 {
                return false;
            }
            let Some(target) = slice.cells.into_iter().next() else {
                return false;
            };
            if is_null_literal_cell(&model.grid, &target) {
                return true;
            }
            let is_temporal = is_temporal_single_ref(origin, table_ref, &target);
            add_direct_linear_term(terms, target, sign, is_temporal);
            true
        }
        Expr::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => {
                extract_direct_linear_inner(inner, origin, -sign, model, terms, uses_sum)
            }
        },
        Expr::Binary { op, left, right } => match op {
            BinaryOp::Add => {
                extract_direct_linear_inner(left, origin, sign, model, terms, uses_sum)
                    && extract_direct_linear_inner(right, origin, sign, model, terms, uses_sum)
            }
            BinaryOp::Sub => {
                extract_direct_linear_inner(left, origin, sign, model, terms, uses_sum)
                    && extract_direct_linear_inner(right, origin, -sign, model, terms, uses_sum)
            }
            BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Pow
            | BinaryOp::Eq
            | BinaryOp::NotEq
            | BinaryOp::Lt
            | BinaryOp::Lte
            | BinaryOp::Gt
            | BinaryOp::Gte => false,
        },
        Expr::FunctionCall { name, args } => {
            if !name.eq_ignore_ascii_case("SUM") {
                return false;
            }
            *uses_sum = true;
            for arg in args {
                match arg {
                    CallArg::Omitted => return false,
                    CallArg::Expr(Expr::Reference(table_ref)) => {
                        let Ok(slice) = resolve_table_ref(origin, table_ref, &model.symbol_table)
                        else {
                            return false;
                        };
                        let is_single = !table_ref.is_slice() && slice.cells.len() == 1;
                        for target in slice.cells {
                            if is_null_literal_cell(&model.grid, &target) {
                                continue;
                            }
                            let is_temporal =
                                is_single && is_temporal_single_ref(origin, table_ref, &target);
                            add_direct_linear_term(terms, target, sign, is_temporal);
                        }
                    }
                    CallArg::Expr(other_expr) => {
                        if !extract_direct_linear_inner(
                            other_expr, origin, sign, model, terms, uses_sum,
                        ) {
                            return false;
                        }
                    }
                }
            }
            true
        }
    }
}

fn extract_direct_linear(
    expr: &Expr,
    origin: &CellId,
    model: &CompiledModel,
) -> Option<DirectLinear> {
    let mut terms = IndexMap::new();
    let mut uses_sum = false;
    if !extract_direct_linear_inner(expr, origin, 1, model, &mut terms, &mut uses_sum) {
        return None;
    }
    terms.retain(|_, term| term.overflowed || term.coeff != 0);
    Some(DirectLinear { terms, uses_sum })
}

fn collect_sum_positive_operands(
    args: &[CallArg],
    origin: &CellId,
    model: &CompiledModel,
    positive_refs: &mut IndexSet<CellId>,
    nested_sets: &mut Vec<IndexSet<CellId>>,
) {
    for arg in args {
        match arg {
            CallArg::Expr(Expr::Reference(table_ref)) => {
                if let Ok(slice) = resolve_table_ref(origin, table_ref, &model.symbol_table) {
                    for target in slice.cells {
                        if !is_null_literal_cell(&model.grid, &target) {
                            positive_refs.insert(target);
                        }
                    }
                }
            }
            CallArg::Expr(
                other @ (Expr::Literal(_)
                | Expr::Unary { .. }
                | Expr::Binary { .. }
                | Expr::FunctionCall { .. }),
            ) => {
                collect_additive_chain(other, origin, model, positive_refs, nested_sets);
            }
            CallArg::Omitted => {}
        }
    }
}

fn collect_additive_chain(
    expr: &Expr,
    origin: &CellId,
    model: &CompiledModel,
    positive_refs: &mut IndexSet<CellId>,
    nested_sets: &mut Vec<IndexSet<CellId>>,
) {
    match expr {
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
        } => {
            collect_additive_chain(left, origin, model, positive_refs, nested_sets);
            collect_additive_chain(right, origin, model, positive_refs, nested_sets);
        }
        Expr::Binary {
            op: BinaryOp::Sub,
            left,
            right,
        } => {
            collect_additive_chain(left, origin, model, positive_refs, nested_sets);
            collect_aggregation_sets(right, origin, model, nested_sets);
        }
        Expr::Reference(table_ref) => {
            if !table_ref.is_slice()
                && let Ok(slice) = resolve_table_ref(origin, table_ref, &model.symbol_table)
                && slice.cells.len() == 1
                && let Some(target) = slice.cells.into_iter().next()
                && !is_null_literal_cell(&model.grid, &target)
            {
                positive_refs.insert(target);
            }
        }
        Expr::FunctionCall { name, args } => {
            if name.eq_ignore_ascii_case("SUM") {
                collect_sum_positive_operands(args, origin, model, positive_refs, nested_sets);
            } else {
                collect_aggregation_sets(expr, origin, model, nested_sets);
            }
        }
        Expr::Literal(_)
        | Expr::Unary { .. }
        | Expr::Binary {
            op:
                BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Pow
                | BinaryOp::Eq
                | BinaryOp::NotEq
                | BinaryOp::Lt
                | BinaryOp::Lte
                | BinaryOp::Gt
                | BinaryOp::Gte,
            ..
        } => {
            collect_aggregation_sets(expr, origin, model, nested_sets);
        }
    }
}

fn is_single_cell_ref(expr: &Expr) -> bool {
    match expr {
        Expr::Reference(table_ref) => !table_ref.is_slice(),
        Expr::Literal(_) | Expr::Unary { .. } | Expr::Binary { .. } | Expr::FunctionCall { .. } => {
            false
        }
    }
}

fn is_number_literal_eq(expr: &Expr, target: f64) -> bool {
    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Number(n) => *n == target,
            Literal::String(_) | Literal::Boolean(_) => false,
        },
        Expr::Reference(_)
        | Expr::Unary { .. }
        | Expr::Binary { .. }
        | Expr::FunctionCall { .. } => false,
    }
}

fn is_two_ref_midpoint(op: BinaryOp, left: &Expr, right: &Expr) -> bool {
    let is_two_ref_add = |e: &Expr| match e {
        Expr::Binary {
            op: BinaryOp::Add,
            left: a,
            right: b,
        } => is_single_cell_ref(a) && is_single_cell_ref(b),
        Expr::Literal(_)
        | Expr::Reference(_)
        | Expr::Unary { .. }
        | Expr::Binary {
            op:
                BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Pow
                | BinaryOp::Eq
                | BinaryOp::NotEq
                | BinaryOp::Lt
                | BinaryOp::Lte
                | BinaryOp::Gt
                | BinaryOp::Gte,
            ..
        }
        | Expr::FunctionCall { .. } => false,
    };

    match op {
        BinaryOp::Div => is_two_ref_add(left) && is_number_literal_eq(right, 2.0),
        BinaryOp::Mul => {
            (is_two_ref_add(left) && is_number_literal_eq(right, 0.5))
                || (is_number_literal_eq(left, 0.5) && is_two_ref_add(right))
        }
        BinaryOp::Add
        | BinaryOp::Sub
        | BinaryOp::Pow
        | BinaryOp::Eq
        | BinaryOp::NotEq
        | BinaryOp::Lt
        | BinaryOp::Lte
        | BinaryOp::Gt
        | BinaryOp::Gte => false,
    }
}

fn collect_aggregation_sets(
    expr: &Expr,
    origin: &CellId,
    model: &CompiledModel,
    out: &mut Vec<IndexSet<CellId>>,
) {
    match expr {
        Expr::Literal(_) | Expr::Reference(_) => {}
        Expr::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => collect_aggregation_sets(inner, origin, model, out),
        },
        Expr::Binary { op, left, right } => match op {
            BinaryOp::Add | BinaryOp::Sub => {
                let mut positive_refs = IndexSet::new();
                let mut nested = Vec::new();
                collect_additive_chain(expr, origin, model, &mut positive_refs, &mut nested);
                if positive_refs.len() >= 2 {
                    out.push(positive_refs);
                }
                out.extend(nested);
            }
            BinaryOp::Mul | BinaryOp::Div if is_two_ref_midpoint(*op, left, right) => {}
            BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Pow
            | BinaryOp::Eq
            | BinaryOp::NotEq
            | BinaryOp::Lt
            | BinaryOp::Lte
            | BinaryOp::Gt
            | BinaryOp::Gte => {
                collect_aggregation_sets(left, origin, model, out);
                collect_aggregation_sets(right, origin, model, out);
            }
        },
        Expr::FunctionCall { name, args } => {
            if name.eq_ignore_ascii_case("SUM") {
                let mut sum_refs = IndexSet::new();
                let mut nested = Vec::new();
                collect_sum_positive_operands(args, origin, model, &mut sum_refs, &mut nested);
                if sum_refs.len() >= 2 {
                    out.push(sum_refs);
                }
                out.extend(nested);
            } else {
                for arg in args {
                    match arg {
                        CallArg::Expr(arg_expr) => {
                            collect_aggregation_sets(arg_expr, origin, model, out);
                        }
                        CallArg::Omitted => {}
                    }
                }
            }
        }
    }
}

fn checked_mul_saturated(a: i64, a_ovf: bool, b: i64, b_ovf: bool) -> (i64, bool) {
    if a_ovf || b_ovf {
        let positive = (a >= 0) == (b >= 0);
        return (if positive { i64::MAX } else { i64::MIN }, true);
    }
    match a.checked_mul(b) {
        Some(prod) => (prod, false),
        None => {
            let positive = (a >= 0) == (b >= 0);
            (if positive { i64::MAX } else { i64::MIN }, true)
        }
    }
}

fn merge_boundary_entry(
    acc: &mut BoundaryExpansion,
    target: CellId,
    contrib_coeff: i64,
    contrib_temporal: bool,
    contrib_overflowed: bool,
) {
    if contrib_overflowed {
        acc.truncated = true;
    }
    match acc.entries.get_mut(&target) {
        Some(existing) => {
            existing.all_temporal &= contrib_temporal;
            if existing.overflowed {
                acc.truncated = true;
            } else if contrib_overflowed {
                existing.overflowed = true;
                existing.coeff = contrib_coeff;
                acc.truncated = true;
            } else {
                match existing.coeff.checked_add(contrib_coeff) {
                    Some(sum) => existing.coeff = sum,
                    None => {
                        existing.overflowed = true;
                        existing.coeff = if contrib_coeff >= 0 {
                            i64::MAX
                        } else {
                            i64::MIN
                        };
                        acc.truncated = true;
                    }
                }
            }
        }
        None => {
            if acc.entries.len() >= SUBTOTAL_BOUNDARY_CAP {
                acc.truncated = true;
            } else {
                acc.entries.insert(
                    target,
                    BoundaryEntry {
                        coeff: contrib_coeff,
                        all_temporal: contrib_temporal,
                        overflowed: contrib_overflowed,
                    },
                );
            }
        }
    }
}

fn expand_boundary_deps<'a>(
    node: &'a CellId,
    agg_set: &IndexSet<CellId>,
    direct_linear: &'a IndexMap<CellId, DirectLinear>,
    memo: &mut HashMap<&'a CellId, Rc<BoundaryExpansion>>,
) -> Rc<BoundaryExpansion> {
    if let Some(cached) = memo.get(node) {
        return Rc::clone(cached);
    }

    let mut acc = BoundaryExpansion {
        entries: IndexMap::new(),
        truncated: false,
    };

    if let Some(lf) = direct_linear.get(node) {
        for (child, term) in &lf.terms {
            if agg_set.contains(child) || !direct_linear.contains_key(child) {
                merge_boundary_entry(
                    &mut acc,
                    child.clone(),
                    term.coeff,
                    term.is_temporal,
                    term.overflowed,
                );
            } else {
                let child_exp = expand_boundary_deps(child, agg_set, direct_linear, memo);
                if child_exp.truncated {
                    acc.truncated = true;
                }
                for (leaf, leaf_entry) in &child_exp.entries {
                    let path_temporal = term.is_temporal || leaf_entry.all_temporal;
                    let (prod_coeff, prod_overflowed) = checked_mul_saturated(
                        term.coeff,
                        term.overflowed,
                        leaf_entry.coeff,
                        leaf_entry.overflowed,
                    );
                    merge_boundary_entry(
                        &mut acc,
                        leaf.clone(),
                        prod_coeff,
                        path_temporal,
                        prod_overflowed,
                    );
                }
            }
        }
    }

    acc.entries
        .retain(|_, entry| entry.overflowed || entry.coeff != 0);

    let rc = Rc::new(acc);
    memo.insert(node, Rc::clone(&rc));
    rc
}

fn collect_subtotal_double_count_diagnostics(
    model: &CompiledModel,
    order: &CanonicalOrder<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let mut direct_linear: IndexMap<CellId, DirectLinear> = IndexMap::new();
    for (cell_id, cell_node) in &model.grid {
        match &cell_node.payload {
            CellPayload::Formula(expr) => {
                if let Some(lf) = extract_direct_linear(expr, cell_id, model) {
                    direct_linear.insert(cell_id.clone(), lf);
                }
            }
            CellPayload::Literal(_) => {}
        }
    }

    if direct_linear.is_empty() {
        return;
    }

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
                    let origin = CellId::new(
                        table_spec.id.clone(),
                        data_row.id.clone(),
                        data_col.id.clone(),
                    );
                    let Some(cell_node) = model.grid.get(&origin) else {
                        continue;
                    };
                    let CellPayload::Formula(expr) = &cell_node.payload else {
                        continue;
                    };

                    let mut agg_sets = Vec::new();
                    collect_aggregation_sets(expr, &origin, model, &mut agg_sets);
                    if agg_sets.is_empty() {
                        continue;
                    }

                    let mut offenders: IndexMap<CellId, IndexSet<CellId>> = IndexMap::new();

                    for agg_set in &agg_sets {
                        if !agg_set.iter().any(|c| direct_linear.contains_key(c)) {
                            continue;
                        }
                        let mut memo: HashMap<&CellId, Rc<BoundaryExpansion>> = HashMap::new();

                        for candidate in agg_set {
                            let Some((cand_key, lf)) = direct_linear.get_key_value(candidate)
                            else {
                                continue;
                            };

                            let boundary =
                                expand_boundary_deps(cand_key, agg_set, &direct_linear, &mut memo);

                            // Exclude 1-cell copies and carry-forwards that are not subtotals.
                            if !lf.uses_sum && lf.terms.len() < 2 && boundary.entries.len() < 2 {
                                continue;
                            }

                            let mut pos_in_s: Vec<&CellId> = Vec::new();
                            let mut non_temporal_pos_in_s: Vec<&CellId> = Vec::new();
                            let mut has_external = boundary.truncated;

                            for (b_cell, entry) in &boundary.entries {
                                if agg_set.contains(b_cell) {
                                    if entry.coeff > 0 {
                                        pos_in_s.push(b_cell);
                                        if !entry.all_temporal {
                                            non_temporal_pos_in_s.push(b_cell);
                                        }
                                    }
                                } else {
                                    has_external = true;
                                }
                            }

                            let full_subsumption = !pos_in_s.is_empty()
                                && !has_external
                                && boundary.entries.len() >= 2;
                            let partial_overlap = !non_temporal_pos_in_s.is_empty()
                                && (lf.uses_sum
                                    || is_summary_cell(&model.grid, cand_key)
                                    || non_temporal_pos_in_s.len() >= 2);

                            if full_subsumption || partial_overlap {
                                let overlapped = if full_subsumption {
                                    &pos_in_s
                                } else {
                                    &non_temporal_pos_in_s
                                };
                                let entry = offenders.entry(cand_key.clone()).or_default();
                                for &comp in overlapped {
                                    entry.insert(comp.clone());
                                }
                            }
                        }
                    }

                    if offenders.is_empty() {
                        continue;
                    }

                    let mut sorted_offenders: Vec<(CellId, Vec<CellId>)> = offenders
                        .into_iter()
                        .map(|(sub, comps)| {
                            let mut sorted_comps: Vec<CellId> = comps.into_iter().collect();
                            sorted_comps.sort_by_key(|cid| order.cell_key(cid));
                            (sub, sorted_comps)
                        })
                        .collect();
                    sorted_offenders.sort_by_key(|(sub, _)| order.cell_key(sub));

                    let details = sorted_offenders
                        .into_iter()
                        .map(|(sub, comps)| {
                            let comp_list = comps
                                .into_iter()
                                .map(|c| c.to_string())
                                .collect::<Vec<_>>()
                                .join(", ");
                            format!("{sub} (overlaps {comp_list})")
                        })
                        .collect::<Vec<_>>()
                        .join("; ");

                    let physical_address = model
                        .layout_map
                        .get_cell(&origin)
                        .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
                        .unwrap_or_default();

                    out.push(Diagnostic {
                        code: DiagnosticCode::SubtotalDoubleCount,
                        severity: DiagnosticSeverity::Warning,
                        origin: None,
                        excel_error: None,
                        is_explicit_na: None,
                        sheet: Some(sheet_id.clone()),
                        table: Some(table_spec.id.clone()),
                        coordinate: Some(origin),
                        physical_address: Some(physical_address),
                        root_causes: Vec::new(),
                        message: format!("Aggregation double-counts subtotal(s): {details}"),
                    });
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// IFERROR_ZERO_IN_DISTRIBUTION
// ---------------------------------------------------------------------------

fn is_zero_literal(expr: &Expr) -> bool {
    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Number(n) => *n == 0.0,
            Literal::String(_) | Literal::Boolean(_) => false,
        },
        Expr::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => is_zero_literal(inner),
        },
        Expr::Reference(_) | Expr::Binary { .. } | Expr::FunctionCall { .. } => false,
    }
}

fn is_iserror_call(expr: &Expr) -> bool {
    match expr {
        Expr::FunctionCall { name, args } => {
            name.eq_ignore_ascii_case("ISERROR")
                && args.len() == 1
                && match args.first() {
                    Some(CallArg::Expr(_)) => true,
                    Some(CallArg::Omitted) | None => false,
                }
        }
        Expr::Literal(_) | Expr::Reference(_) | Expr::Unary { .. } | Expr::Binary { .. } => false,
    }
}

fn is_not_iserror_call(expr: &Expr) -> bool {
    match expr {
        Expr::FunctionCall { name, args } => {
            name.eq_ignore_ascii_case("NOT")
                && args.len() == 1
                && match args.first() {
                    Some(CallArg::Expr(inner)) => is_iserror_call(inner),
                    Some(CallArg::Omitted) | None => false,
                }
        }
        Expr::Literal(_) | Expr::Reference(_) | Expr::Unary { .. } | Expr::Binary { .. } => false,
    }
}

fn is_zero_on_error_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => is_zero_on_error_expr(inner),
        },
        Expr::FunctionCall { name, args } => {
            let upper = name.to_ascii_uppercase();
            match upper.as_str() {
                "ROUND" | "ROUNDUP" | "ROUNDDOWN" => match args.first() {
                    Some(CallArg::Expr(inner)) => is_zero_on_error_expr(inner),
                    Some(CallArg::Omitted) | None => false,
                },
                "IFERROR" => match args.get(1) {
                    Some(CallArg::Expr(fallback)) => {
                        is_zero_literal(fallback) || is_zero_on_error_expr(fallback)
                    }
                    Some(CallArg::Omitted) | None => false,
                },
                "IF" => {
                    let Some(CallArg::Expr(cond)) = args.first() else {
                        return false;
                    };
                    if is_iserror_call(cond) {
                        match args.get(1) {
                            Some(CallArg::Expr(z)) => {
                                is_zero_literal(z) || is_zero_on_error_expr(z)
                            }
                            Some(CallArg::Omitted) | None => false,
                        }
                    } else if is_not_iserror_call(cond) {
                        match args.get(2) {
                            Some(CallArg::Expr(z)) => {
                                is_zero_literal(z) || is_zero_on_error_expr(z)
                            }
                            Some(CallArg::Omitted) | None => false,
                        }
                    } else {
                        false
                    }
                }
                _ => false,
            }
        }
        Expr::Literal(_) | Expr::Reference(_) | Expr::Binary { .. } => false,
    }
}

fn cell_resolves_to_zero_on_error(start: &CellId, model: &CompiledModel) -> Option<CellId> {
    let mut current = start.clone();
    let mut visited: HashSet<CellId> = HashSet::new();
    while visited.insert(current.clone()) {
        let node = model.grid.get(&current)?;
        match &node.payload {
            CellPayload::Literal(_) => return None,
            CellPayload::Formula(expr) => {
                if is_zero_on_error_expr(expr) {
                    return Some(current);
                }
                if let Expr::Reference(table_ref) = expr
                    && !table_ref.is_slice()
                    && let Ok(slice) = resolve_table_ref(&current, table_ref, &model.symbol_table)
                    && slice.cells.len() == 1
                    && let Some(next_cell) = slice.cells.into_iter().next()
                {
                    current = next_cell;
                    continue;
                }
                return None;
            }
        }
    }
    None
}

struct DistributionTrapHits {
    functions: IndexSet<String>,
    trapped_cells: IndexSet<CellId>,
    has_inline: bool,
}

fn check_distribution_arg(
    fn_name: &str,
    arg_expr: &Expr,
    origin: &CellId,
    model: &CompiledModel,
    hits: &mut DistributionTrapHits,
) {
    if is_zero_on_error_expr(arg_expr) {
        hits.functions.insert(fn_name.to_string());
        hits.has_inline = true;
        return;
    }
    if let Expr::Reference(table_ref) = arg_expr
        && let Ok(slice) = resolve_table_ref(origin, table_ref, &model.symbol_table)
    {
        for cell_id in slice.cells {
            if let Some(trapped) = cell_resolves_to_zero_on_error(&cell_id, model) {
                hits.functions.insert(fn_name.to_string());
                hits.trapped_cells.insert(trapped);
            }
        }
    }
}

fn scan_distribution_traps(
    expr: &Expr,
    origin: &CellId,
    model: &CompiledModel,
    hits: &mut DistributionTrapHits,
) {
    match expr {
        Expr::Literal(_) | Expr::Reference(_) => {}
        Expr::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => scan_distribution_traps(inner, origin, model, hits),
        },
        Expr::Binary { op, left, right } => match op {
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Pow
            | BinaryOp::Eq
            | BinaryOp::NotEq
            | BinaryOp::Lt
            | BinaryOp::Lte
            | BinaryOp::Gt
            | BinaryOp::Gte => {
                scan_distribution_traps(left, origin, model, hits);
                scan_distribution_traps(right, origin, model, hits);
            }
        },
        Expr::FunctionCall { name, args } => {
            let upper = name.to_ascii_uppercase();
            match upper.as_str() {
                "AVERAGE" | "MEDIAN" | "STDEV.S" => {
                    for arg in args {
                        match arg {
                            CallArg::Expr(arg_expr) => {
                                check_distribution_arg(&upper, arg_expr, origin, model, hits);
                            }
                            CallArg::Omitted => {}
                        }
                    }
                }
                "PERCENTILE.INC" => match args.first() {
                    Some(CallArg::Expr(arg_expr)) => {
                        check_distribution_arg(&upper, arg_expr, origin, model, hits);
                    }
                    Some(CallArg::Omitted) | None => {}
                },
                "MIN" => {
                    let has_slice = args.iter().any(|arg| match arg {
                        CallArg::Expr(Expr::Reference(r)) => r.is_slice(),
                        CallArg::Expr(
                            Expr::Literal(_)
                            | Expr::Unary { .. }
                            | Expr::Binary { .. }
                            | Expr::FunctionCall { .. },
                        )
                        | CallArg::Omitted => false,
                    });
                    if args.len() >= 3 || has_slice {
                        for arg in args {
                            match arg {
                                CallArg::Expr(arg_expr) => {
                                    check_distribution_arg(&upper, arg_expr, origin, model, hits);
                                }
                                CallArg::Omitted => {}
                            }
                        }
                    }
                }
                _ => {}
            }

            for arg in args {
                match arg {
                    CallArg::Expr(arg_expr) => {
                        scan_distribution_traps(arg_expr, origin, model, hits);
                    }
                    CallArg::Omitted => {}
                }
            }
        }
    }
}

fn collect_iferror_zero_in_distribution_diagnostics(
    model: &CompiledModel,
    order: &CanonicalOrder<'_>,
    out: &mut Vec<Diagnostic>,
) {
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
                    let origin = CellId::new(
                        table_spec.id.clone(),
                        data_row.id.clone(),
                        data_col.id.clone(),
                    );
                    let Some(cell_node) = model.grid.get(&origin) else {
                        continue;
                    };
                    let CellPayload::Formula(expr) = &cell_node.payload else {
                        continue;
                    };

                    let mut hits = DistributionTrapHits {
                        functions: IndexSet::new(),
                        trapped_cells: IndexSet::new(),
                        has_inline: false,
                    };
                    scan_distribution_traps(expr, &origin, model, &mut hits);
                    if !hits.has_inline && hits.trapped_cells.is_empty() {
                        continue;
                    }

                    let fn_list = hits.functions.into_iter().collect::<Vec<_>>().join(", ");
                    let mut sources: Vec<String> = Vec::new();
                    if !hits.trapped_cells.is_empty() {
                        let mut sorted_cells: Vec<CellId> =
                            hits.trapped_cells.into_iter().collect();
                        sorted_cells.sort_by_key(|cid| order.cell_key(cid));
                        for cid in sorted_cells {
                            sources.push(cid.to_string());
                        }
                    }
                    if hits.has_inline {
                        sources.push("inline zero-on-error expression".to_string());
                    }

                    let physical_address = model
                        .layout_map
                        .get_cell(&origin)
                        .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
                        .unwrap_or_default();

                    out.push(Diagnostic {
                        code: DiagnosticCode::IferrorZeroInDistribution,
                        severity: DiagnosticSeverity::Warning,
                        origin: None,
                        excel_error: None,
                        is_explicit_na: None,
                        sheet: Some(sheet_id.clone()),
                        table: Some(table_spec.id.clone()),
                        coordinate: Some(origin),
                        physical_address: Some(physical_address),
                        root_causes: Vec::new(),
                        message: format!(
                            "Distribution function ({fn_list}) consumes zero-on-error trap from {}",
                            sources.join(", ")
                        ),
                    });
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// DEAD_VECTOR_EXPR
// ---------------------------------------------------------------------------

fn collect_dead_vector_expr_diagnostics(model: &CompiledModel, out: &mut Vec<Diagnostic>) {
    for sheet_spec in &model.manifest.sheets {
        let sheet_id = SheetId::from(sheet_spec.name.as_str());
        for table_id in sheet_spec.table_ids() {
            let Some(table_spec) = model.tables.get(table_id) else {
                continue;
            };
            let data_cols: Vec<&DataColumnSpec> = table_spec
                .columns
                .iter()
                .filter_map(|c| match c {
                    ColumnSpec::Data(d) => Some(d),
                    ColumnSpec::Gutter => None,
                })
                .collect();
            let measure_cols: Vec<&DataColumnSpec> = data_cols
                .iter()
                .copied()
                .filter(|d| match d.role {
                    AxisRole::Measure => true,
                    AxisRole::Descriptor => false,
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

            // Row-vector expressions (`row.expr`) in declaration order
            for row in &data_rows {
                if row.expr.is_some()
                    && measure_cols
                        .iter()
                        .all(|col| row.cells.contains_key(&col.id))
                {
                    let message = if measure_cols.is_empty() {
                        format!(
                            "Row '{}' defines a vector expr on a table with no measure columns; it applies to 0 cells",
                            row.id
                        )
                    } else {
                        format!(
                            "Row '{}' defines a vector expr overridden in every measure column; it applies to 0 cells",
                            row.id
                        )
                    };
                    out.push(Diagnostic {
                        code: DiagnosticCode::DeadVectorExpr,
                        severity: DiagnosticSeverity::Warning,
                        origin: None,
                        excel_error: None,
                        is_explicit_na: None,
                        sheet: Some(sheet_id.clone()),
                        table: Some(table_spec.id.clone()),
                        coordinate: None,
                        physical_address: None,
                        root_causes: Vec::new(),
                        message,
                    });
                }
            }

            // Column-vector expressions (`col.expr`) in declaration order
            for col in &data_cols {
                if col.expr.is_none() {
                    continue;
                }
                let dead_message = match col.role {
                    AxisRole::Descriptor => Some(format!(
                        "Descriptor column '{}' defines a vector expr; vector formulas never broadcast into descriptor columns",
                        col.id
                    )),
                    AxisRole::Measure => {
                        if data_rows.iter().all(|row| row.cells.contains_key(&col.id)) {
                            Some(format!(
                                "Column '{}' defines a vector expr overridden in every data row; it applies to 0 cells",
                                col.id
                            ))
                        } else {
                            None
                        }
                    }
                };
                if let Some(message) = dead_message {
                    out.push(Diagnostic {
                        code: DiagnosticCode::DeadVectorExpr,
                        severity: DiagnosticSeverity::Warning,
                        origin: None,
                        excel_error: None,
                        is_explicit_na: None,
                        sheet: Some(sheet_id.clone()),
                        table: Some(table_spec.id.clone()),
                        coordinate: None,
                        physical_address: None,
                        root_causes: Vec::new(),
                        message,
                    });
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// FORMULA_COMPLEXITY, VECTOR_LITERAL_OVERRIDE & UNREFERENCED_INPUT
// ---------------------------------------------------------------------------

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
                    let utf16_len = model
                        .lowered_map
                        .get(&cell_id)
                        .map_or(0, |f| f.encode_utf16().count());

                    let exceeds_refs = ref_count > FORMULA_COMPLEXITY_MAX_REFS;
                    let exceeds_utf16 = utf16_len > FORMULA_COMPLEXITY_MAX_UTF16;
                    if !exceeds_refs && !exceeds_utf16 {
                        continue;
                    }

                    let message = match (exceeds_refs, exceeds_utf16) {
                        (true, true) => format!(
                            "Formula has {ref_count} syntactic references (>{FORMULA_COMPLEXITY_MAX_REFS}) and {utf16_len} lowered UTF-16 code units (>{FORMULA_COMPLEXITY_MAX_UTF16})"
                        ),
                        (true, false) => format!(
                            "Formula has {ref_count} syntactic references (exceeds threshold of {FORMULA_COMPLEXITY_MAX_REFS})"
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

fn is_inherited_vector_cell(row: &DataRowSpec, col_id: &ColId) -> bool {
    !row.cells.contains_key(col_id)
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

            // Row-vector rules (`row.expr`): anchor strictly on inherited vector cells so
            // boundary 0D formula overrides (e.g. historical reconstructions or trailing totals)
            // do not falsely bracket adjacent literals.
            for row in &data_rows {
                if row.expr.is_none() {
                    continue;
                }
                let first_inherited = measure_cols
                    .iter()
                    .position(|col| is_inherited_vector_cell(row, &col.id));
                let last_inherited = measure_cols
                    .iter()
                    .rposition(|col| is_inherited_vector_cell(row, &col.id));
                if let (Some(first), Some(last)) = (first_inherited, last_inherited) {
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
                if col.expr.is_none() {
                    continue;
                }
                let first_inherited = data_rows
                    .iter()
                    .position(|row| is_inherited_vector_cell(row, &col.id));
                let last_inherited = data_rows
                    .iter()
                    .rposition(|row| is_inherited_vector_cell(row, &col.id));
                if let (Some(first), Some(last)) = (first_inherited, last_inherited) {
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

// ---------------------------------------------------------------------------
// FORMULA_HARDCODED_LITERAL
// ---------------------------------------------------------------------------

fn extract_signed_number_literal(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Number(n) => Some(*n),
            Literal::String(_) | Literal::Boolean(_) => None,
        },
        Expr::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => extract_signed_number_literal(inner).map(|n| -n),
        },
        Expr::Reference(_) | Expr::Binary { .. } | Expr::FunctionCall { .. } => None,
    }
}

fn is_exempt_numeric_literal(n: f64) -> bool {
    n == 0.0 || n == 1.0 || n == 2.0 || n == -1.0 || n == -2.0
}

fn is_exempt_api_literal_slot(fn_name: &str, arg_idx: usize) -> bool {
    let upper = if fn_name.bytes().any(|b| b.is_ascii_lowercase()) {
        std::borrow::Cow::Owned(fn_name.to_ascii_uppercase())
    } else {
        std::borrow::Cow::Borrowed(fn_name)
    };
    match upper.as_ref() {
        "ROUND" | "ROUNDUP" | "ROUNDDOWN" => arg_idx == 1,
        "PMT" | "PV" | "FV" | "NPER" => arg_idx == 4,
        "RATE" => arg_idx == 4 || arg_idx == 5,
        "IRR" => arg_idx == 1,
        "XIRR" => arg_idx == 2,
        "YEARFRAC" => arg_idx == 2,
        "XLOOKUP" => arg_idx == 4 || arg_idx == 5,
        "XMATCH" => arg_idx == 2 || arg_idx == 3,
        "INDEX" => arg_idx == 1 || arg_idx == 2,
        "DATE" => arg_idx <= 2,
        "PERCENTILE.INC" => arg_idx == 1,
        _ => false,
    }
}

fn scan_hardcoded_numeric_literals(expr: &Expr, flagged: &mut IndexSet<String>) {
    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Number(n) => {
                if !is_exempt_numeric_literal(*n) {
                    flagged.insert(format_number_literal(*n));
                }
            }
            Literal::String(_) | Literal::Boolean(_) => {}
        },
        Expr::Reference(_) => {}
        Expr::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => {
                if let Some(signed_val) = extract_signed_number_literal(expr) {
                    if !is_exempt_numeric_literal(signed_val) {
                        flagged.insert(format_number_literal(signed_val));
                    }
                } else {
                    scan_hardcoded_numeric_literals(inner, flagged);
                }
            }
        },
        Expr::Binary { op, left, right } => match op {
            BinaryOp::Pow
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Eq
            | BinaryOp::NotEq
            | BinaryOp::Lt
            | BinaryOp::Lte
            | BinaryOp::Gt
            | BinaryOp::Gte => {
                scan_hardcoded_numeric_literals(left, flagged);
                scan_hardcoded_numeric_literals(right, flagged);
            }
        },
        Expr::FunctionCall { name, args } => {
            for (idx, arg) in args.iter().enumerate() {
                match arg {
                    CallArg::Omitted => {}
                    CallArg::Expr(arg_expr) => {
                        if extract_signed_number_literal(arg_expr).is_some()
                            && is_exempt_api_literal_slot(name, idx)
                        {
                            continue;
                        }
                        scan_hardcoded_numeric_literals(arg_expr, flagged);
                    }
                }
            }
        }
    }
}

fn collect_formula_hardcoded_literal_diagnostics(model: &CompiledModel, out: &mut Vec<Diagnostic>) {
    for sheet_spec in &model.manifest.sheets {
        let sheet_id = SheetId::from(sheet_spec.name.as_str());
        for table_id in sheet_spec.table_ids() {
            let Some(table_spec) = model.tables.get(table_id) else {
                continue;
            };
            for row in &table_spec.rows {
                let data_row = match row {
                    RowSpec::Data(data_row) => data_row,
                    RowSpec::SectionHeader(_) | RowSpec::Gutter => continue,
                };
                for col in &table_spec.columns {
                    let data_col = match col {
                        ColumnSpec::Data(data_col) => data_col,
                        ColumnSpec::Gutter => continue,
                    };
                    let cell_id = CellId::new(
                        table_spec.id.clone(),
                        data_row.id.clone(),
                        data_col.id.clone(),
                    );
                    let Some(cell_node) = model.grid.get(&cell_id) else {
                        continue;
                    };
                    let expr = match &cell_node.payload {
                        CellPayload::Formula(expr) => expr,
                        CellPayload::Literal(_) => continue,
                    };

                    let mut flagged = IndexSet::new();
                    scan_hardcoded_numeric_literals(expr, &mut flagged);
                    if flagged.is_empty() {
                        continue;
                    }

                    let literals = flagged.into_iter().collect::<Vec<_>>().join(", ");
                    let physical_address = model
                        .layout_map
                        .get_cell(&cell_id)
                        .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
                        .unwrap_or_default();

                    out.push(Diagnostic {
                        code: DiagnosticCode::FormulaHardcodedLiteral,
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
                            "Formula contains hardcoded numeric literal(s): {literals}; move constants or assumptions into labeled cells and reference them"
                        ),
                    });
                }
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

pub(super) fn collect_unreferenced_input_diagnostics(
    model: &CompiledModel,
    input_table_set: &IndexSet<&TableId>,
    out: &mut Vec<Diagnostic>,
) {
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
                out.push(Diagnostic {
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
