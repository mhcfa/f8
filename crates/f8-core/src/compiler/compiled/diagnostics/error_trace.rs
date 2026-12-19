//! AST error-origin tracer for runtime Excel errors.

use std::cmp::Ordering;
use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};

use crate::compiler::compiled::CompiledModel;
use crate::compiler::compiled::model::CellError;
use crate::compiler::eval::ValueLookup;
use crate::compiler::eval::expr::eval_expr_validated;
use crate::compiler::graph::resolve_table_ref;
use crate::compiler::ir::cell::CellPayload;
use crate::compiler::ir::id::CellId;
use crate::compiler::ir::symbol::SymbolTable;
use crate::compiler::lowering::address::format_sheet_address;
use crate::expr::ast::{BinaryOp, CallArg, Expr, Literal, UnaryOp};
use crate::functions::FunctionRegistry;
use crate::functions::lookup::search::{MatchMode, SearchMode, find_match_index};
use crate::model::id::SheetId;
use crate::value::{CellValue, ExcelError, f64_to_strict_integer};

use super::{
    CanonicalOrder, Diagnostic, DiagnosticCode, DiagnosticSeverity, MAX_CHECK_TARGETS,
    RuntimeErrorOrigin,
};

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

pub(super) struct TracedRuntimeError {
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

pub(super) fn trace_runtime_errors(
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

pub(super) fn runtime_error_to_diagnostic(err: &TracedRuntimeError) -> Diagnostic {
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
