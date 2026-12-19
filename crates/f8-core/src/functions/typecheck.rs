//! Pass 4 single-pass bottom-up static AST type checker (`validate_and_synth_expr`).

use std::convert::Infallible;

use indexmap::IndexSet;

use crate::expr::ast::{BinaryOp, CallArg, Expr, Literal, TableRef, UnaryOp};
use crate::functions::binder::resolve_parameter;
use crate::functions::error::FunctionError;
use crate::functions::registry::FunctionRegistry;
use crate::functions::traits::{
    BranchPolicy, ExcelFunction, LookupPolicy, MAX_EXCEL_FORMULA_NESTING, MAX_EXCEL_FUNCTION_ARGS,
    ParamKind, ParamType, ParameterDef, RolePolicy, ShapePolicy, ValidationPolicy,
};
use crate::model::MAX_EXCEL_FORMULA_STRING_UTF16;
use crate::model::id::{ColId, RowId, TableId};
use crate::model::table::AxisRole;
use crate::value::{TypeError, ValueType};

/// Unifies concrete non-`Empty`, non-`Error` [`ValueType`]s left-to-right across branch result arms.
#[derive(Debug, Clone, Copy)]
struct BranchTypeUnifier {
    function: &'static str,
    unified: Option<ValueType>,
}

impl BranchTypeUnifier {
    const fn new(function: &'static str) -> Self {
        Self {
            function,
            unified: None,
        }
    }

    const fn with_initial(function: &'static str, initial: Option<ValueType>) -> Self {
        Self {
            function,
            unified: initial,
        }
    }

    const fn unified(&self) -> Option<ValueType> {
        self.unified
    }

    fn record(
        &mut self,
        position: usize,
        candidate: Option<ValueType>,
    ) -> Result<Option<ValueType>, TypeError> {
        let Some(concrete) = candidate else {
            return Ok(self.unified);
        };
        match self.unified {
            None => {
                self.unified = Some(concrete);
                Ok(self.unified)
            }
            Some(expected) => {
                if concrete == expected {
                    Ok(self.unified)
                } else {
                    Err(TypeError::IncompatibleBranchTypes {
                        function: self.function,
                        position,
                        expected,
                        found: concrete,
                    })
                }
            }
        }
    }
}

/// Static metadata for a resolved [`TableRef`] during Pass 4a type checking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticRef {
    /// Number of rows in the resolved reference.
    pub rows: usize,
    /// Number of columns in the resolved reference.
    pub cols: usize,
    /// Uniform column axis role (`Measure` or `Descriptor`) of the resolved reference.
    pub axis_role: AxisRole,
    /// Per-cell static value types in row-major order (empty when element types are unavailable).
    pub elem_types: Vec<Option<ValueType>>,
    /// Resolved cell coordinates in row-major order (empty when coordinate identity is unavailable).
    pub cells: Vec<(TableId, RowId, ColId)>,
}

/// Error produced during static AST expression and slice-shape validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageAError<E> {
    /// Static function signature, value-type, or slice-shape error.
    Function(FunctionError),
    /// Coordinate resolution error while inspecting a [`TableRef`].
    Resolve(E),
}

impl<E> From<FunctionError> for StageAError<E> {
    fn from(err: FunctionError) -> Self {
        Self::Function(err)
    }
}

impl<E> From<TypeError> for StageAError<E> {
    fn from(err: TypeError) -> Self {
        Self::Function(FunctionError::Type(err))
    }
}

impl FunctionRegistry {
    /// Validates an invocation signature against registered arity bounds, variadic rules, and positional omission rules.
    pub fn validate_call(
        &self,
        name: &str,
        args: &[CallArg],
    ) -> Result<&dyn ExcelFunction, FunctionError> {
        let func = self
            .lookup(name)
            .ok_or_else(|| FunctionError::UnknownFunction(name.to_string()))?;

        validate_signature(func, args)?;

        Ok(func)
    }

    /// Statically validates function signatures, value types, branch monomorphism, and syntactic scalar-slice
    /// exclusions across all active and dormant branches of `expr`.
    pub fn validate_expr(&self, expr: &Expr) -> Result<(), FunctionError> {
        match self.validate_expr_with_shapes(expr, |_| Ok::<_, Infallible>(None)) {
            Ok(()) => Ok(()),
            Err(StageAError::Function(err)) => Err(err),
            Err(StageAError::Resolve(never)) => match never {},
        }
    }

    /// Statically validates `expr` using `resolve_ref` to inspect [`TableRef`] dimensions, column axis role, and optional element types.
    pub fn validate_expr_with_shapes<E, F>(
        &self,
        expr: &Expr,
        resolve_ref: F,
    ) -> Result<(), StageAError<E>>
    where
        F: FnMut(&TableRef) -> Result<Option<StaticRef>, E>,
    {
        self.validate_and_synth_expr(expr, resolve_ref)?;
        Ok(())
    }

    /// Single-pass bottom-up static AST validator and return-type synthesizer.
    pub fn validate_and_synth_expr<E, F>(
        &self,
        expr: &Expr,
        mut resolve_ref: F,
    ) -> Result<Option<ValueType>, StageAError<E>>
    where
        F: FnMut(&TableRef) -> Result<Option<StaticRef>, E>,
    {
        self.synth_expr(expr, 0, &mut resolve_ref)
    }

    fn synth_expr<E, F>(
        &self,
        expr: &Expr,
        call_depth: usize,
        resolve_ref: &mut F,
    ) -> Result<Option<ValueType>, StageAError<E>>
    where
        F: FnMut(&TableRef) -> Result<Option<StaticRef>, E>,
    {
        match expr {
            Expr::Literal(lit) => {
                let vt = match lit {
                    Literal::Number(_) => ValueType::Number,
                    Literal::String(s) => {
                        if s.len() > MAX_EXCEL_FORMULA_STRING_UTF16 {
                            let utf16_len = s.encode_utf16().count();
                            if utf16_len > MAX_EXCEL_FORMULA_STRING_UTF16 {
                                return Err(StageAError::Function(
                                    FunctionError::FormulaStringLiteralTooLong {
                                        utf16_len,
                                        max: MAX_EXCEL_FORMULA_STRING_UTF16,
                                    },
                                ));
                            }
                        }
                        ValueType::Text
                    }
                    Literal::Boolean(_) => ValueType::Boolean,
                };
                Ok(Some(vt))
            }

            Expr::Reference(table_ref) => {
                let resolved = resolve_ref(table_ref).map_err(StageAError::Resolve)?;
                if table_ref.is_slice() {
                    let (rows, cols) = resolved.as_ref().map_or((0, 0), |r| (r.rows, r.cols));
                    return Err(StageAError::Function(FunctionError::SliceInScalarContext {
                        rows,
                        cols,
                    }));
                }
                let Some(res) = resolved else {
                    return Ok(None);
                };
                if res.rows * res.cols > 1 {
                    return Err(StageAError::Function(FunctionError::SliceInScalarContext {
                        rows: res.rows,
                        cols: res.cols,
                    }));
                }
                Ok(res.elem_types.first().copied().flatten())
            }

            Expr::Unary { op, expr: inner } => match op {
                UnaryOp::Neg => {
                    if let Some(found) = self.synth_expr(inner, call_depth, resolve_ref)?
                        && found != ValueType::Number
                    {
                        return Err(StageAError::Function(FunctionError::Type(
                            TypeError::InvalidOperandType {
                                operator: op.as_str(),
                                expected: ValueType::Number,
                                found,
                            },
                        )));
                    }
                    Ok(Some(ValueType::Number))
                }
            },

            Expr::Binary { op, left, right } => match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Pow => {
                    if let Some(found) = self.synth_expr(left, call_depth, resolve_ref)?
                        && found != ValueType::Number
                    {
                        return Err(StageAError::Function(FunctionError::Type(
                            TypeError::InvalidOperandType {
                                operator: op.as_str(),
                                expected: ValueType::Number,
                                found,
                            },
                        )));
                    }
                    if let Some(found) = self.synth_expr(right, call_depth, resolve_ref)?
                        && found != ValueType::Number
                    {
                        return Err(StageAError::Function(FunctionError::Type(
                            TypeError::InvalidOperandType {
                                operator: op.as_str(),
                                expected: ValueType::Number,
                                found,
                            },
                        )));
                    }
                    Ok(Some(ValueType::Number))
                }
                BinaryOp::Eq
                | BinaryOp::NotEq
                | BinaryOp::Lt
                | BinaryOp::Lte
                | BinaryOp::Gt
                | BinaryOp::Gte => {
                    let left_vt = self.synth_expr(left, call_depth, resolve_ref)?;
                    let right_vt = self.synth_expr(right, call_depth, resolve_ref)?;
                    if let (Some(l_vt), Some(r_vt)) = (left_vt, right_vt)
                        && l_vt != r_vt
                    {
                        return Err(StageAError::Function(FunctionError::Type(
                            TypeError::IncompatibleComparison {
                                operator: op.as_str(),
                                left: l_vt,
                                right: r_vt,
                            },
                        )));
                    }
                    Ok(Some(ValueType::Boolean))
                }
            },

            Expr::FunctionCall { name, args } => {
                let next_depth = call_depth + 1;
                if next_depth > MAX_EXCEL_FORMULA_NESTING {
                    return Err(StageAError::Function(
                        FunctionError::FormulaNestingTooDeep {
                            depth: next_depth,
                            max: MAX_EXCEL_FORMULA_NESTING,
                        },
                    ));
                }
                let func = self.validate_call(name, args)?;
                match func.validation_policy() {
                    ValidationPolicy::Standard => self.synth_positional_call(
                        func,
                        args,
                        PositionalPolicy::Standard,
                        next_depth,
                        resolve_ref,
                    ),
                    ValidationPolicy::UniqueCellAggregation => self.synth_positional_call(
                        func,
                        args,
                        PositionalPolicy::UniqueCellAggregation,
                        next_depth,
                        resolve_ref,
                    ),
                    ValidationPolicy::ShapeCoupled(shape_policy) => self.synth_positional_call(
                        func,
                        args,
                        PositionalPolicy::ShapeCoupled(shape_policy),
                        next_depth,
                        resolve_ref,
                    ),
                    ValidationPolicy::Branch(branch_policy) => {
                        self.synth_branch_call(func, args, branch_policy, next_depth, resolve_ref)
                    }
                    ValidationPolicy::Lookup(lookup_policy) => {
                        self.synth_lookup_call(func, args, lookup_policy, next_depth, resolve_ref)
                    }
                }
            }
        }
    }

    fn synth_and_check_param<E, F>(
        &self,
        arg_expr: &Expr,
        function: &'static str,
        param: &ParameterDef,
        position: usize,
        call_depth: usize,
        resolve_ref: &mut F,
    ) -> Result<Option<ValueType>, StageAError<E>>
    where
        F: FnMut(&TableRef) -> Result<Option<StaticRef>, E>,
    {
        let vt_opt = self.synth_expr(arg_expr, call_depth, resolve_ref)?;
        if let Some(found) = vt_opt {
            check_param_value_type(found, function, param.name, position, param.param_type)?;
        }
        Ok(vt_opt)
    }

    fn resolve_arg_shapes<E, F>(
        func: &dyn ExcelFunction,
        args: &[CallArg],
        resolve_ref: &mut F,
    ) -> Result<ResolvedArgShapes, StageAError<E>>
    where
        F: FnMut(&TableRef) -> Result<Option<StaticRef>, E>,
    {
        let mut shapes: Vec<Option<(usize, usize)>> = Vec::with_capacity(args.len());
        let mut resolved_refs: Vec<Option<StaticRef>> = Vec::with_capacity(args.len());

        for (idx, call_arg) in args.iter().enumerate() {
            let param = resolve_parameter(func, idx)?;
            let arg_expr = match call_arg {
                CallArg::Expr(expr) => expr,
                CallArg::Omitted => {
                    shapes.push(None);
                    resolved_refs.push(None);
                    continue;
                }
            };

            match (param.kind, arg_expr) {
                (ParamKind::Range | ParamKind::ScalarOrRange, Expr::Reference(table_ref)) => {
                    let resolved = resolve_ref(table_ref).map_err(StageAError::Resolve)?;
                    shapes.push(resolved.as_ref().map(|r| (r.rows, r.cols)));
                    resolved_refs.push(resolved);
                }
                (ParamKind::Scalar | ParamKind::Lazy, Expr::Reference(table_ref)) => {
                    let resolved = resolve_ref(table_ref).map_err(StageAError::Resolve)?;
                    if table_ref.is_slice() {
                        let (rows, cols) = resolved.as_ref().map_or((0, 0), |r| (r.rows, r.cols));
                        return Err(StageAError::Function(FunctionError::SliceInScalarContext {
                            rows,
                            cols,
                        }));
                    }
                    if let Some(res) = &resolved
                        && res.rows * res.cols > 1
                    {
                        return Err(StageAError::Function(FunctionError::SliceInScalarContext {
                            rows: res.rows,
                            cols: res.cols,
                        }));
                    }
                    shapes.push(Some((1, 1)));
                    resolved_refs.push(resolved);
                }
                (
                    ParamKind::Range,
                    Expr::Literal(_)
                    | Expr::Unary { .. }
                    | Expr::Binary { .. }
                    | Expr::FunctionCall { .. },
                ) => {
                    return Err(StageAError::Function(FunctionError::InvalidArgumentKind {
                        function: func.name(),
                        expected: "range",
                        found: "scalar",
                    }));
                }
                (
                    ParamKind::ScalarOrRange | ParamKind::Scalar | ParamKind::Lazy,
                    Expr::Literal(_)
                    | Expr::Unary { .. }
                    | Expr::Binary { .. }
                    | Expr::FunctionCall { .. },
                ) => {
                    shapes.push(Some((1, 1)));
                    resolved_refs.push(None);
                }
            }
        }

        Ok((shapes, resolved_refs))
    }

    fn synth_resolved_scalar_arg<E, F>(
        &self,
        func: &dyn ExcelFunction,
        args: &[CallArg],
        resolved_refs: &[Option<StaticRef>],
        idx: usize,
        call_depth: usize,
        resolve_ref: &mut F,
    ) -> Result<Option<ValueType>, StageAError<E>>
    where
        F: FnMut(&TableRef) -> Result<Option<StaticRef>, E>,
    {
        let arg_expr = match args.get(idx) {
            Some(CallArg::Expr(expr)) => expr,
            Some(CallArg::Omitted) | None => return Ok(None),
        };
        let param = resolve_parameter(func, idx)?;
        let position = idx + 1;
        match arg_expr {
            Expr::Reference(_) => {
                let vt_opt = resolved_refs
                    .get(idx)
                    .and_then(Option::as_ref)
                    .and_then(|res| res.elem_types.first().copied().flatten());
                if let Some(found) = vt_opt {
                    check_param_value_type(
                        found,
                        func.name(),
                        param.name,
                        position,
                        param.param_type,
                    )?;
                }
                Ok(vt_opt)
            }
            Expr::Literal(_)
            | Expr::Unary { .. }
            | Expr::Binary { .. }
            | Expr::FunctionCall { .. } => self.synth_and_check_param(
                arg_expr,
                func.name(),
                param,
                position,
                call_depth,
                resolve_ref,
            ),
        }
    }

    fn synth_positional_call<E, F>(
        &self,
        func: &dyn ExcelFunction,
        args: &[CallArg],
        call_policy: PositionalPolicy,
        call_depth: usize,
        resolve_ref: &mut F,
    ) -> Result<Option<ValueType>, StageAError<E>>
    where
        F: FnMut(&TableRef) -> Result<Option<StaticRef>, E>,
    {
        // Pass A: Resolve reference shapes/roles and validate `ParamKind::Range` and scalar-slice constraints.
        let (shapes, resolved_refs) = Self::resolve_arg_shapes(func, args, resolve_ref)?;

        // Pass B: Coupled slice-shape invariants run before role and element value-type checks.
        if let PositionalPolicy::ShapeCoupled(shape_policy) = call_policy {
            validate_shape_policy(func.name(), shape_policy, &shapes)?;
        }

        // Pass C: Declarative `RolePolicy::MeasureOnly` runs before duplicate-ref and element `ParamType` checks.
        validate_role_policies(func, &resolved_refs)?;

        if matches!(call_policy, PositionalPolicy::UniqueCellAggregation) {
            validate_unique_aggregation_refs(func.name(), &resolved_refs)?;
        }

        // Pass D: Per-argument value-type and subtree validation.
        for (idx, call_arg) in args.iter().enumerate() {
            let param = resolve_parameter(func, idx)?;
            let position = idx + 1;
            let arg_expr = match call_arg {
                CallArg::Expr(expr) => expr,
                CallArg::Omitted => continue,
            };
            match (param.kind, arg_expr) {
                (
                    ParamKind::Range
                    | ParamKind::ScalarOrRange
                    | ParamKind::Scalar
                    | ParamKind::Lazy,
                    Expr::Reference(_),
                ) => {
                    if let Some(res) = resolved_refs.get(idx).and_then(Option::as_ref) {
                        validate_static_range_elem_types(
                            res,
                            func.name(),
                            param.name,
                            position,
                            param.param_type,
                        )?;
                    }
                }
                (
                    ParamKind::Range,
                    Expr::Literal(_)
                    | Expr::Unary { .. }
                    | Expr::Binary { .. }
                    | Expr::FunctionCall { .. },
                ) => {
                    return Err(StageAError::Function(FunctionError::InvalidArgumentKind {
                        function: func.name(),
                        expected: "range",
                        found: "scalar",
                    }));
                }
                (
                    ParamKind::ScalarOrRange | ParamKind::Scalar | ParamKind::Lazy,
                    Expr::Literal(_)
                    | Expr::Unary { .. }
                    | Expr::Binary { .. }
                    | Expr::FunctionCall { .. },
                ) => {
                    self.synth_and_check_param(
                        arg_expr,
                        func.name(),
                        param,
                        position,
                        call_depth,
                        resolve_ref,
                    )?;
                }
            }
        }

        Ok(func.return_type())
    }

    fn synth_branch_call<E, F>(
        &self,
        func: &dyn ExcelFunction,
        args: &[CallArg],
        branch_policy: BranchPolicy,
        call_depth: usize,
        resolve_ref: &mut F,
    ) -> Result<Option<ValueType>, StageAError<E>>
    where
        F: FnMut(&TableRef) -> Result<Option<StaticRef>, E>,
    {
        // Pass A: Resolve reference shapes/roles and validate scalar-slice constraints.
        let (_, resolved_refs) = Self::resolve_arg_shapes(func, args, resolve_ref)?;

        // Pass C: Declarative `RolePolicy::MeasureOnly` runs before parameter and branch type checks.
        validate_role_policies(func, &resolved_refs)?;

        // Pass D: Selector value-type check followed by left-to-right branch arm unification.
        let start_idx = match branch_policy {
            BranchPolicy::If | BranchPolicy::Choose => {
                self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    0,
                    call_depth,
                    resolve_ref,
                )?;
                1
            }
            BranchPolicy::ErrorTrap => 0,
        };

        let mut unifier = BranchTypeUnifier::new(func.name());
        for idx in start_idx..args.len() {
            let arm_vt = self.synth_resolved_scalar_arg(
                func,
                args,
                &resolved_refs,
                idx,
                call_depth,
                resolve_ref,
            )?;
            unifier.record(idx + 1, arm_vt)?;
        }

        Ok(unifier.unified())
    }

    fn synth_lookup_call<E, F>(
        &self,
        func: &dyn ExcelFunction,
        args: &[CallArg],
        lookup_policy: LookupPolicy,
        call_depth: usize,
        resolve_ref: &mut F,
    ) -> Result<Option<ValueType>, StageAError<E>>
    where
        F: FnMut(&TableRef) -> Result<Option<StaticRef>, E>,
    {
        // Pass A: Resolve reference shapes and validate `ParamKind::Range` / scalar-slice constraints.
        let (shapes, resolved_refs) = Self::resolve_arg_shapes(func, args, resolve_ref)?;

        match lookup_policy {
            LookupPolicy::Index => {
                // Pass B: Coupled rank/arity invariant before role and value-type checks.
                if args.len() == 2
                    && let Some((rows, cols)) = shapes.first().copied().flatten()
                    && rows > 1
                    && cols > 1
                {
                    return Err(StageAError::Function(
                        FunctionError::MissingColumnIndexFor2DSlice {
                            function: func.name(),
                            rows,
                            cols,
                        },
                    ));
                }

                // Pass C: Declarative `RolePolicy::MeasureOnly` runs before element homogeneity checks.
                validate_role_policies(func, &resolved_refs)?;

                // Pass D: Left-to-right element homogeneity and argument type validation (pos 1..=3).
                let arr_vt = match resolved_refs.first().and_then(Option::as_ref) {
                    Some(res) => validate_homogeneous_elem_types(
                        &res.elem_types,
                        None,
                        func.name(),
                        "array",
                        1,
                    )?,
                    None => None,
                };
                self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    1,
                    call_depth,
                    resolve_ref,
                )?;
                self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    2,
                    call_depth,
                    resolve_ref,
                )?;
                Ok(arr_vt)
            }

            LookupPolicy::Xlookup => {
                // Pass B: 1D rank and parallel dimension invariants before role and value-type checks.
                let l_shape = shapes.get(1).copied().flatten();
                let r_shape = shapes.get(2).copied().flatten();
                require_1d_slice(func.name(), "lookup_array", l_shape)?;
                require_1d_slice(func.name(), "return_array", r_shape)?;
                if let (Some((lr, lc)), Some((rr, rc))) = (l_shape, r_shape)
                    && (lr, lc) != (rr, rc)
                {
                    return Err(StageAError::Function(FunctionError::DimensionMismatch {
                        function: func.name(),
                        expected_rows: lr,
                        expected_cols: lc,
                        found_rows: rr,
                        found_cols: rc,
                    }));
                }

                // Pass C: Declarative `RolePolicy::MeasureOnly` runs before element homogeneity checks.
                validate_role_policies(func, &resolved_refs)?;

                // Pass D: Left-to-right synthesis, homogeneity, and branch unification (pos 1..=6).
                let lookup_vt = self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    0,
                    call_depth,
                    resolve_ref,
                )?;

                if let Some(res_l) = resolved_refs.get(1).and_then(Option::as_ref) {
                    validate_homogeneous_elem_types(
                        &res_l.elem_types,
                        lookup_vt,
                        func.name(),
                        "lookup_array",
                        2,
                    )?;
                }

                let ret_vt = match resolved_refs.get(2).and_then(Option::as_ref) {
                    Some(res_r) => validate_homogeneous_elem_types(
                        &res_r.elem_types,
                        None,
                        func.name(),
                        "return_array",
                        3,
                    )?,
                    None => None,
                };
                let mut unifier = BranchTypeUnifier::with_initial(func.name(), ret_vt);

                let nf_vt = self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    3,
                    call_depth,
                    resolve_ref,
                )?;
                unifier.record(4, nf_vt)?;

                self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    4,
                    call_depth,
                    resolve_ref,
                )?;
                self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    5,
                    call_depth,
                    resolve_ref,
                )?;

                Ok(unifier.unified())
            }

            LookupPolicy::Xmatch => {
                // Pass B: 1D rank invariant before role and value-type checks.
                let l_shape = shapes.get(1).copied().flatten();
                require_1d_slice(func.name(), "lookup_array", l_shape)?;

                // Pass C: Declarative `RolePolicy::MeasureOnly` runs before element homogeneity checks.
                validate_role_policies(func, &resolved_refs)?;

                // Pass D: Left-to-right synthesis and homogeneity validation (pos 1..=4).
                let lookup_vt = self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    0,
                    call_depth,
                    resolve_ref,
                )?;

                if let Some(res_l) = resolved_refs.get(1).and_then(Option::as_ref) {
                    validate_homogeneous_elem_types(
                        &res_l.elem_types,
                        lookup_vt,
                        func.name(),
                        "lookup_array",
                        2,
                    )?;
                }

                self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    2,
                    call_depth,
                    resolve_ref,
                )?;
                self.synth_resolved_scalar_arg(
                    func,
                    args,
                    &resolved_refs,
                    3,
                    call_depth,
                    resolve_ref,
                )?;

                Ok(Some(ValueType::Number))
            }
        }
    }
}

type ResolvedArgShapes = (Vec<Option<(usize, usize)>>, Vec<Option<StaticRef>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PositionalPolicy {
    Standard,
    UniqueCellAggregation,
    ShapeCoupled(ShapePolicy),
}

fn validate_unique_aggregation_refs(
    function: &'static str,
    resolved_refs: &[Option<StaticRef>],
) -> Result<(), FunctionError> {
    let mut seen: IndexSet<&(TableId, RowId, ColId)> = IndexSet::new();
    for res in resolved_refs.iter().flatten() {
        for cell in &res.cells {
            if !seen.insert(cell) {
                return Err(FunctionError::DuplicateAggregationReference {
                    function,
                    table: cell.0.clone(),
                    row: cell.1.clone(),
                    col: cell.2.clone(),
                });
            }
        }
    }
    Ok(())
}

fn validate_role_policies(
    func: &dyn ExcelFunction,
    resolved_refs: &[Option<StaticRef>],
) -> Result<(), FunctionError> {
    for (idx, res_opt) in resolved_refs.iter().enumerate() {
        let param = resolve_parameter(func, idx)?;
        if param.role_policy == RolePolicy::MeasureOnly
            && let Some(res) = res_opt
            && res.axis_role == AxisRole::Descriptor
        {
            return Err(FunctionError::DescriptorReferenceNotAllowed {
                function: func.name(),
                param: param.name,
                position: idx + 1,
            });
        }
    }
    Ok(())
}

fn validate_homogeneous_elem_types(
    elem_types: &[Option<ValueType>],
    initial_vt: Option<ValueType>,
    function: &'static str,
    param: &'static str,
    position: usize,
) -> Result<Option<ValueType>, FunctionError> {
    let mut expected_vt = initial_vt;
    for &vt_opt in elem_types {
        let Some(vt) = vt_opt else {
            continue;
        };
        match expected_vt {
            None => expected_vt = Some(vt),
            Some(exp_vt) => {
                if vt != exp_vt {
                    return Err(FunctionError::Type(TypeError::InvalidArgumentType {
                        function,
                        param,
                        position,
                        expected: exp_vt,
                        found: vt,
                    }));
                }
            }
        }
    }
    Ok(expected_vt)
}

fn validate_static_range_elem_types(
    res: &StaticRef,
    function: &'static str,
    param: &'static str,
    position: usize,
    param_type: ParamType,
) -> Result<(), FunctionError> {
    let Some(expected) = param_type.expected_value_type() else {
        return Ok(());
    };
    for &vt_opt in &res.elem_types {
        let Some(found) = vt_opt else {
            continue;
        };
        if found != expected {
            return Err(FunctionError::Type(TypeError::InvalidArgumentType {
                function,
                param,
                position,
                expected,
                found,
            }));
        }
    }
    Ok(())
}

fn check_param_value_type(
    found: ValueType,
    function: &'static str,
    param: &'static str,
    position: usize,
    param_type: ParamType,
) -> Result<(), FunctionError> {
    if let Some(expected) = param_type.expected_value_type()
        && found != expected
    {
        return Err(FunctionError::Type(TypeError::InvalidArgumentType {
            function,
            param,
            position,
            expected,
            found,
        }));
    }
    Ok(())
}

fn require_1d_slice(
    function: &'static str,
    param: &'static str,
    shape: Option<(usize, usize)>,
) -> Result<(), FunctionError> {
    if let Some((rows, cols)) = shape
        && rows > 1
        && cols > 1
    {
        return Err(FunctionError::ExpectedOneDimensionalSlice {
            function,
            param,
            rows,
            cols,
        });
    }
    Ok(())
}

fn validate_shape_policy(
    function: &'static str,
    policy: ShapePolicy,
    shapes: &[Option<(usize, usize)>],
) -> Result<(), FunctionError> {
    match policy {
        ShapePolicy::EqualAllRanges => {
            let mut present = shapes.iter().copied().flatten();
            if let Some((exp_r, exp_c)) = present.next() {
                for (r, c) in present {
                    if (r, c) != (exp_r, exp_c) {
                        return Err(FunctionError::DimensionMismatch {
                            function,
                            expected_rows: exp_r,
                            expected_cols: exp_c,
                            found_rows: r,
                            found_cols: c,
                        });
                    }
                }
            }
        }
        ShapePolicy::OneDimEqualLength {
            first_idx,
            first_param,
            second_idx,
            second_param,
        } => {
            let first_shape = shapes.get(first_idx).copied().flatten();
            let second_shape = shapes.get(second_idx).copied().flatten();
            require_1d_slice(function, first_param, first_shape)?;
            require_1d_slice(function, second_param, second_shape)?;
            if let (Some((r1, c1)), Some((r2, c2))) = (first_shape, second_shape) {
                let len1 = r1 * c1;
                let len2 = r2 * c2;
                if len1 != len2 {
                    return Err(FunctionError::LengthMismatch {
                        function,
                        expected: len1,
                        found: len2,
                    });
                }
            }
        }
    }
    Ok(())
}

/// Validates argument count and omitted parameter eligibility against a resolved function.
pub(crate) fn validate_signature(
    func: &dyn ExcelFunction,
    args: &[CallArg],
) -> Result<(), FunctionError> {
    let min = func.min_args();
    if args.len() < min {
        return Err(FunctionError::TooFewArguments {
            function: func.name(),
            expected: min,
            found: args.len(),
        });
    }

    let effective_max = func
        .max_args()
        .map_or(MAX_EXCEL_FUNCTION_ARGS, |m| m.min(MAX_EXCEL_FUNCTION_ARGS));
    if args.len() > effective_max {
        return Err(FunctionError::TooManyArguments {
            function: func.name(),
            expected: effective_max,
            found: args.len(),
        });
    }

    let last_present = args
        .iter()
        .rposition(|arg| !matches!(arg, CallArg::Omitted));

    for (i, arg) in args.iter().enumerate() {
        match arg {
            CallArg::Expr(_) => {}
            CallArg::Omitted => {
                let param = resolve_parameter(func, i)?;
                if !param.requirement.is_optional() {
                    return Err(FunctionError::CannotOmitRequiredArgument {
                        function: func.name(),
                        param: param.name,
                        position: i + 1,
                    });
                }
                if last_present.is_none_or(|last| i >= last) {
                    return Err(FunctionError::CannotOmitTrailingArgument {
                        function: func.name(),
                        param: param.name,
                        position: i + 1,
                    });
                }
            }
        }
    }
    Ok(())
}
