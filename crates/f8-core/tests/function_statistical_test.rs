#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::io::Read;

use indexmap::IndexMap;

use f8_core::compiler::Compiler;
use f8_core::compiler::emission::EmissionOptions;
use f8_core::compiler::eval::{EvalError, eval_expr};
use f8_core::compiler::ir::id::CellId;
use f8_core::compiler::ir::symbol::SymbolTable;
use f8_core::expr::ast::Expr;
use f8_core::functions::traits::{
    EmptyPolicy, EvalContext, FunctionArg, ParamKind, ParamType, ReferenceKind, RolePolicy,
};
use f8_core::functions::{
    FunctionCategory, FunctionError, FunctionRegistry, StageAError, StaticRef, ValidationPolicy,
};
use f8_core::model::id::{ColId, RowId, SheetId, TableId};
use f8_core::model::manifest::{ProjectManifest, SheetSpec};
use f8_core::model::table::{AxisRole, CellInput, ColumnSpec, RowSpec, TableSpec};
use f8_core::value::{CellValue, ExcelError, TypeError, ValueType};

/// Mock evaluation context for direct unit tests.
#[derive(Default)]
struct MockEvalContext;

impl EvalContext for MockEvalContext {
    fn eval_expr(&self, _expr: &Expr) -> Result<CellValue, FunctionError> {
        Ok(CellValue::Number(100.0))
    }
}

fn make_eval_fixture() -> (SymbolTable, CellId, IndexMap<CellId, CellValue>) {
    let mut symbols = SymbolTable::new();
    let sheet_id = SheetId::from("Sheet1");
    let spec = TableSpec {
        id: TableId::from("T"),
        title: "T".into(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![
            ColumnSpec::descriptor("label", "Label"),
            ColumnSpec::new("val"),
            ColumnSpec::new("val2"),
        ],
        rows: vec![
            RowSpec::new("r1"),
            RowSpec::new("r2"),
            RowSpec::new("r3"),
            RowSpec::new("r4"),
            RowSpec::new("empty"),
        ],
        conditional_formats: Vec::new(),
    };
    symbols.register_table(sheet_id, &spec).unwrap();

    let origin = CellId::new("T", "r1", "val");
    let mut values = IndexMap::new();
    values.insert(CellId::new("T", "r1", "label"), CellValue::Text("A".into()));
    values.insert(CellId::new("T", "r2", "label"), CellValue::Text("B".into()));
    values.insert(CellId::new("T", "r3", "label"), CellValue::Text("C".into()));
    values.insert(CellId::new("T", "r4", "label"), CellValue::Text("D".into()));
    values.insert(
        CellId::new("T", "empty", "label"),
        CellValue::Text("E".into()),
    );

    values.insert(CellId::new("T", "r1", "val"), CellValue::Number(10.0));
    values.insert(CellId::new("T", "r2", "val"), CellValue::Number(20.0));
    values.insert(CellId::new("T", "r3", "val"), CellValue::Number(30.0));
    values.insert(CellId::new("T", "r4", "val"), CellValue::Number(40.0));
    values.insert(CellId::new("T", "empty", "val"), CellValue::Empty);

    values.insert(CellId::new("T", "r1", "val2"), CellValue::Empty);
    values.insert(CellId::new("T", "r2", "val2"), CellValue::Empty);
    values.insert(CellId::new("T", "r3", "val2"), CellValue::Empty);
    values.insert(CellId::new("T", "r4", "val2"), CellValue::Empty);
    values.insert(CellId::new("T", "empty", "val2"), CellValue::Empty);
    (symbols, origin, values)
}

fn assert_rel_close(actual: f64, expected: f64, tol: f64, label: &str) {
    assert!(
        actual.is_finite(),
        "{label}: expected finite {expected:?}, got {actual:?}"
    );
    let diff = (actual - expected).abs();
    let max_err = tol * expected.abs();
    assert!(
        diff <= max_err,
        "{label}: expected {expected:?}, got {actual:?} (abs_diff={diff:.3e}, rel_err={:.3e}, tol={tol:.1e})",
        if expected == 0.0 {
            diff
        } else {
            diff / expected.abs()
        }
    );
}

#[test]
fn test_scenario_3_statistical_taxonomy_and_catalog_invariants() {
    let registry = FunctionRegistry::standard();
    assert_eq!(registry.len(), 45);
    assert_eq!(FunctionCategory::Statistical.as_str(), "Statistical");
    assert_eq!(FunctionCategory::Statistical.to_string(), "Statistical");

    let stat_names: Vec<&str> = registry
        .iter()
        .filter(|(_, f)| f.category() == FunctionCategory::Statistical)
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        stat_names,
        vec![
            "MEDIAN",
            "STDEV.S",
            "PERCENTILE.INC",
            "NORM.S.DIST",
            "NORM.S.INV",
        ]
    );

    let math_count = registry
        .iter()
        .filter(|(_, f)| f.category() == FunctionCategory::Math)
        .count();
    assert_eq!(math_count, 13);

    // Metadata invariant sweep across all FunctionCategory::Statistical functions
    for (name, func) in registry.iter() {
        if func.category() == FunctionCategory::Statistical {
            assert_eq!(
                func.return_type(),
                Some(ValueType::Number),
                "Statistical function {name} must return Some(ValueType::Number)"
            );
            let expected_policy = match name {
                "MEDIAN" | "STDEV.S" => ValidationPolicy::UniqueCellAggregation,
                _ => ValidationPolicy::Standard,
            };
            assert_eq!(
                func.validation_policy(),
                expected_policy,
                "Statistical function {name} must use {expected_policy:?}"
            );
            for param in func.parameters() {
                if name == "NORM.S.DIST" && param.name == "cumulative" {
                    assert_eq!(param.param_type, ParamType::Boolean);
                } else {
                    assert_eq!(
                        param.param_type,
                        ParamType::Number,
                        "{name} param {} must enforce ParamType::Number",
                        param.name
                    );
                }
                match param.kind {
                    ParamKind::Range | ParamKind::ScalarOrRange => {
                        assert_eq!(
                            param.role_policy,
                            RolePolicy::MeasureOnly,
                            "{name} param {} must enforce RolePolicy::MeasureOnly",
                            param.name
                        );
                        assert_eq!(
                            param.empty_policy,
                            EmptyPolicy::AllowInSlice,
                            "{name} param {} must enforce EmptyPolicy::AllowInSlice",
                            param.name
                        );
                    }
                    ParamKind::Scalar => {
                        assert_eq!(
                            param.empty_policy,
                            EmptyPolicy::Forbid,
                            "{name} scalar param {} must enforce EmptyPolicy::Forbid",
                            param.name
                        );
                    }
                    ParamKind::Lazy => {
                        panic!("Statistical function {name} should not have Lazy param");
                    }
                }
            }
        }
    }

    // Case-insensitive lookup for all statistical functions
    for (canonical, aliases) in [
        ("MEDIAN", ["MEDIAN", "median", "Median"]),
        ("STDEV.S", ["STDEV.S", "stdev.s", "Stdev.S"]),
        (
            "PERCENTILE.INC",
            ["PERCENTILE.INC", "percentile.inc", "Percentile.Inc"],
        ),
        ("NORM.S.DIST", ["NORM.S.DIST", "norm.s.dist", "Norm.S.Dist"]),
        ("NORM.S.INV", ["NORM.S.INV", "norm.s.inv", "Norm.S.Inv"]),
    ] {
        for alias in aliases {
            let func = registry
                .lookup(alias)
                .unwrap_or_else(|| panic!("missing statistical function {alias}"));
            assert_eq!(func.name(), canonical);
            assert_eq!(func.category(), FunctionCategory::Statistical);
            assert!(registry.get(alias).is_some());
        }
    }

    // Legacy compatibility aliases and algebraic wrappers must remain unregistered
    for legacy in [
        "STDEV",
        "STDEVP",
        "PERCENTILE",
        "NORMSDIST",
        "NORMSINV",
        "NORM.DIST",
        "NORM.INV",
        "VAR.S",
        "STDEV.P",
        "QUARTILE.INC",
        "PERCENTILE.EXC",
    ] {
        assert!(
            registry.lookup(legacy).is_none(),
            "legacy/excluded alias {legacy} must remain unregistered"
        );
    }
}

#[test]
fn test_median_odd_even_sparse_overflow_and_errors() {
    let registry = FunctionRegistry::standard();
    let median = registry.lookup("MEDIAN").unwrap();
    let ctx = MockEvalContext;

    // 1. Odd count of numbers: [10, 50, 20] -> sorted [10, 20, 50] -> median is 20
    let odd_range = FunctionArg::range(
        3,
        1,
        vec![
            CellValue::Number(10.0),
            CellValue::Number(50.0),
            CellValue::Number(20.0),
        ],
        ReferenceKind::Slice,
    );
    assert_eq!(
        median.evaluate(&[odd_range], &ctx).unwrap(),
        CellValue::Number(20.0)
    );

    // 2. Even count of numbers: [10, 40, 20, 30] -> sorted [10, 20, 30, 40] -> median is 25
    let even_range = FunctionArg::range(
        4,
        1,
        vec![
            CellValue::Number(10.0),
            CellValue::Number(40.0),
            CellValue::Number(20.0),
            CellValue::Number(30.0),
        ],
        ReferenceKind::Slice,
    );
    assert_eq!(
        median.evaluate(&[even_range], &ctx).unwrap(),
        CellValue::Number(25.0)
    );

    // 3. Sparse numeric slice skips Empty cells
    let sparse_range = FunctionArg::range(
        5,
        1,
        vec![
            CellValue::Number(100.0),
            CellValue::Empty,
            CellValue::Number(300.0),
            CellValue::Empty,
            CellValue::Number(200.0),
        ],
        ReferenceKind::Slice,
    );
    assert_eq!(
        median.evaluate(&[sparse_range], &ctx).unwrap(),
        CellValue::Number(200.0)
    );

    // 4. All-empty numeric slice returns #NUM!
    let empty_range = FunctionArg::range(
        2,
        1,
        vec![CellValue::Empty, CellValue::Empty],
        ReferenceKind::Slice,
    );
    assert_eq!(
        median.evaluate(&[empty_range], &ctx).unwrap(),
        CellValue::Error(ExcelError::Num)
    );

    // 5. Overflow in even-count midpoint routes through CellValue::number -> #NUM!
    let extreme_slice = FunctionArg::range(
        2,
        1,
        vec![CellValue::Number(1e308), CellValue::Number(1e308)],
        ReferenceKind::Slice,
    );
    assert_eq!(
        median.evaluate(&[extreme_slice], &ctx).unwrap(),
        CellValue::Error(ExcelError::Num)
    );

    // 6. Direct scalar boolean or text fails in Pass 4a with InvalidArgumentType
    for (formula, pos, found) in [
        ("MEDIAN(10, TRUE)", 2, ValueType::Boolean),
        ("MEDIAN(10, \"invalid\")", 2, ValueType::Text),
    ] {
        assert_eq!(
            registry.validate_expr(&Expr::parse(formula).unwrap()),
            Err(FunctionError::Type(TypeError::InvalidArgumentType {
                function: "MEDIAN",
                param: "number1",
                position: pos,
                expected: ValueType::Number,
                found,
            }))
        );
    }

    // 7. Error in range bubbles immediately
    let error_range = FunctionArg::range(
        2,
        1,
        vec![CellValue::Number(10.0), CellValue::Error(ExcelError::Ref)],
        ReferenceKind::Slice,
    );
    assert_eq!(
        median.evaluate(&[error_range], &ctx).unwrap(),
        CellValue::Error(ExcelError::Ref)
    );

    // 8. Too few arguments (0 args) fails in Pass 4a and direct evaluate
    assert_eq!(
        registry.validate_expr(&Expr::parse("MEDIAN()").unwrap()),
        Err(FunctionError::TooFewArguments {
            function: "MEDIAN",
            expected: 1,
            found: 0,
        })
    );
    assert_eq!(
        median.evaluate(&[], &ctx),
        Err(FunctionError::TooFewArguments {
            function: "MEDIAN",
            expected: 1,
            found: 0,
        })
    );
}

#[test]
fn test_scenario_4_stdev_s_nominal_precision_sparse_and_errors() {
    let registry = FunctionRegistry::standard();
    let stdev = registry.lookup("STDEV.S").unwrap();
    let ctx = MockEvalContext;
    let (symbols, origin, values) = make_eval_fixture();

    // 1. Nominal 1D and 2D ranges: [10, 20, 30, 40] -> 12.909944487358056
    let expected_10_40 = (500.0_f64 / 3.0).sqrt();
    let range_1d = FunctionArg::range(
        4,
        1,
        vec![
            CellValue::Number(10.0),
            CellValue::Number(20.0),
            CellValue::Number(30.0),
            CellValue::Number(40.0),
        ],
        ReferenceKind::Slice,
    );
    let CellValue::Number(res_1d) = stdev.evaluate(&[range_1d], &ctx).unwrap() else {
        panic!("expected numeric STDEV.S result");
    };
    assert_rel_close(res_1d, expected_10_40, 1e-12, "STDEV.S 1D [10..40]");

    let range_2d = FunctionArg::range(
        2,
        2,
        vec![
            CellValue::Number(10.0),
            CellValue::Number(20.0),
            CellValue::Number(30.0),
            CellValue::Number(40.0),
        ],
        ReferenceKind::Slice,
    );
    let CellValue::Number(res_2d) = stdev.evaluate(&[range_2d], &ctx).unwrap() else {
        panic!("expected numeric STDEV.S 2D result");
    };
    assert_rel_close(
        res_2d,
        expected_10_40,
        1e-12,
        "STDEV.S 2D [[10,20],[30,40]]",
    );

    // 2. Constant series (exact and non-dyadic [0.1, 0.1, 0.1]) return exact +0.0
    for series in [
        vec![5.0, 5.0, 5.0],
        vec![0.1, 0.1, 0.1],
        vec![0.3, 0.3, 0.3],
    ] {
        let arg = FunctionArg::range(
            series.len(),
            1,
            series.iter().copied().map(CellValue::Number).collect(),
            ReferenceKind::Slice,
        );
        let res = stdev.evaluate(&[arg], &ctx).unwrap();
        assert_eq!(res, CellValue::Number(0.0));
        if let CellValue::Number(n) = res {
            assert_eq!(n.to_bits(), 0.0_f64.to_bits());
        }
    }

    // 3. Shifted series avoid catastrophic cancellation: [1e9+1..3] and [1e12+1..3] -> 1.0
    for shift in [1e9_f64, 1e12_f64] {
        let arg = FunctionArg::range(
            3,
            1,
            vec![
                CellValue::Number(shift + 1.0),
                CellValue::Number(shift + 2.0),
                CellValue::Number(shift + 3.0),
            ],
            ReferenceKind::Slice,
        );
        assert_eq!(
            stdev.evaluate(&[arg], &ctx).unwrap(),
            CellValue::Number(1.0)
        );
    }

    // 4. Variadic with all-empty slice + scalars: [all_empty_slice, 10, 20] -> sqrt(50)
    let variadic_expr = Expr::parse("STDEV.S(T[\"r1\"..\"r4\", \"val2\"], 10, 20)").unwrap();
    let CellValue::Number(res_var) =
        eval_expr(&variadic_expr, &origin, &values, &symbols, &registry).unwrap()
    else {
        panic!("expected numeric variadic STDEV.S result");
    };
    assert_rel_close(res_var, 50.0_f64.sqrt(), 1e-14, "STDEV.S variadic sparse");

    // 5. Fewer than 2 numeric values -> #DIV/0!
    assert_eq!(
        stdev
            .evaluate(&[FunctionArg::Scalar(CellValue::Number(5.0))], &ctx)
            .unwrap(),
        CellValue::Error(ExcelError::Div0)
    );
    let single_sparse = FunctionArg::range(
        3,
        1,
        vec![CellValue::Empty, CellValue::Number(42.0), CellValue::Empty],
        ReferenceKind::Slice,
    );
    assert_eq!(
        stdev.evaluate(&[single_sparse], &ctx).unwrap(),
        CellValue::Error(ExcelError::Div0)
    );
    let all_empty = FunctionArg::range(
        2,
        1,
        vec![CellValue::Empty, CellValue::Empty],
        ReferenceKind::Slice,
    );
    assert_eq!(
        stdev.evaluate(&[all_empty], &ctx).unwrap(),
        CellValue::Error(ExcelError::Div0)
    );

    // 6. Extreme overflow -> #NUM!, extreme underflow -> +0.0
    let overflow_sq = FunctionArg::range(
        3,
        1,
        vec![
            CellValue::Number(1e200),
            CellValue::Number(2e200),
            CellValue::Number(3e200),
        ],
        ReferenceKind::Slice,
    );
    assert_eq!(
        stdev.evaluate(&[overflow_sq], &ctx).unwrap(),
        CellValue::Error(ExcelError::Num)
    );
    let overflow_sum = FunctionArg::range(
        2,
        1,
        vec![CellValue::Number(1e308), CellValue::Number(1e308)],
        ReferenceKind::Slice,
    );
    assert_eq!(
        stdev.evaluate(&[overflow_sum], &ctx).unwrap(),
        CellValue::Error(ExcelError::Num)
    );
    let underflow_sq = FunctionArg::range(
        3,
        1,
        vec![
            CellValue::Number(1e-200),
            CellValue::Number(2e-200),
            CellValue::Number(3e-200),
        ],
        ReferenceKind::Slice,
    );
    assert_eq!(
        stdev.evaluate(&[underflow_sq], &ctx).unwrap(),
        CellValue::Number(0.0)
    );

    // 7. Upstream error bubbles immediately
    let err_slice = FunctionArg::range(
        3,
        1,
        vec![
            CellValue::Number(10.0),
            CellValue::Error(ExcelError::Ref),
            CellValue::Number(20.0),
        ],
        ReferenceKind::Slice,
    );
    assert_eq!(
        stdev.evaluate(&[err_slice], &ctx).unwrap(),
        CellValue::Error(ExcelError::Ref)
    );

    // 8. Strict typing, Descriptor column rejection, single-cell Empty rejection, arity
    let desc_expr = Expr::parse("STDEV.S(T[\"r1\"..\"r4\", \"label\"])").unwrap();
    let mut resolve_desc =
        |_: &f8_core::expr::TableRef| -> Result<Option<StaticRef>, &'static str> {
            Ok(Some(StaticRef {
                rows: 4,
                cols: 1,
                axis_role: AxisRole::Descriptor,
                elem_types: vec![Some(ValueType::Number); 4],
                cells: Vec::new(),
            }))
        };
    assert_eq!(
        registry.validate_expr_with_shapes(&desc_expr, &mut resolve_desc),
        Err(StageAError::Function(
            FunctionError::DescriptorReferenceNotAllowed {
                function: "STDEV.S",
                param: "number1",
                position: 1,
            }
        ))
    );

    for (bad_formula, found) in [
        ("STDEV.S(\"text\", 2)", ValueType::Text),
        ("STDEV.S(1, TRUE)", ValueType::Boolean),
    ] {
        assert!(matches!(
            registry.validate_expr(&Expr::parse(bad_formula).unwrap()),
            Err(FunctionError::Type(TypeError::InvalidArgumentType {
                function: "STDEV.S",
                expected: ValueType::Number,
                found: f,
                ..
            })) if f == found
        ));
    }

    let single_empty_expr = Expr::parse("STDEV.S(T[\"empty\", \"val\"], 10)").unwrap();
    assert!(matches!(
        eval_expr(&single_empty_expr, &origin, &values, &symbols, &registry),
        Err(EvalError::Type {
            source: TypeError::EmptyArgument {
                function: "STDEV.S",
                param: "number1",
                position: 1,
            },
            ..
        })
    ));

    assert_eq!(
        stdev.evaluate(&[], &ctx),
        Err(FunctionError::TooFewArguments {
            function: "STDEV.S",
            expected: 1,
            found: 0,
        })
    );
}

#[test]
fn test_scenario_5_percentile_inc_interpolation_bubbling_and_strict_typing() {
    let registry = FunctionRegistry::standard();
    let pct = registry.lookup("PERCENTILE.INC").unwrap();
    let ctx = MockEvalContext;
    let (symbols, origin, values) = make_eval_fixture();

    // 1. Nominal 1D unsorted [40, 10, 30, 20] at 0.25 / 0.5 / 0.75 -> 17.5 / 25.0 / 32.5
    let unsorted_1d = FunctionArg::range(
        4,
        1,
        vec![
            CellValue::Number(40.0),
            CellValue::Number(10.0),
            CellValue::Number(30.0),
            CellValue::Number(20.0),
        ],
        ReferenceKind::Slice,
    );
    for (k, expected) in [(0.25, 17.5), (0.5, 25.0), (0.75, 32.5)] {
        let res = pct
            .evaluate(
                &[
                    unsorted_1d.clone(),
                    FunctionArg::Scalar(CellValue::Number(k)),
                ],
                &ctx,
            )
            .unwrap();
        assert_eq!(res, CellValue::Number(expected), "k={k}");
    }

    // 2. Non-uniform [5, 10, 20, 40] at 0 / 0.25 / 1 -> 5.0 / 8.75 / 40.0
    let non_uniform = FunctionArg::range(
        4,
        1,
        vec![
            CellValue::Number(5.0),
            CellValue::Number(10.0),
            CellValue::Number(20.0),
            CellValue::Number(40.0),
        ],
        ReferenceKind::Slice,
    );
    for (k, expected) in [(0.0, 5.0), (0.25, 8.75), (1.0, 40.0)] {
        let res = pct
            .evaluate(
                &[
                    non_uniform.clone(),
                    FunctionArg::Scalar(CellValue::Number(k)),
                ],
                &ctx,
            )
            .unwrap();
        assert_eq!(res, CellValue::Number(expected), "k={k}");
    }

    // 3. 2D range [[10, 20], [30, 40]] at 0.3 -> 19.0
    let range_2d = FunctionArg::range(
        2,
        2,
        vec![
            CellValue::Number(10.0),
            CellValue::Number(20.0),
            CellValue::Number(30.0),
            CellValue::Number(40.0),
        ],
        ReferenceKind::Slice,
    );
    assert_eq!(
        pct.evaluate(
            &[range_2d, FunctionArg::Scalar(CellValue::Number(0.3))],
            &ctx
        )
        .unwrap(),
        CellValue::Number(19.0)
    );

    // 4. Single-value sparse slice [null, 42, null] and single-cell range return 42.0
    let single_sparse = FunctionArg::range(
        3,
        1,
        vec![CellValue::Empty, CellValue::Number(42.0), CellValue::Empty],
        ReferenceKind::Slice,
    );
    for k in [0.0, 0.25, 1.0] {
        assert_eq!(
            pct.evaluate(
                &[
                    single_sparse.clone(),
                    FunctionArg::Scalar(CellValue::Number(k))
                ],
                &ctx
            )
            .unwrap(),
            CellValue::Number(42.0)
        );
    }
    let single_cell = FunctionArg::range(
        1,
        1,
        vec![CellValue::Number(42.0)],
        ReferenceKind::SingleCell,
    );
    assert_eq!(
        pct.evaluate(
            &[single_cell, FunctionArg::Scalar(CellValue::Number(0.5))],
            &ctx
        )
        .unwrap(),
        CellValue::Number(42.0)
    );

    // 5. Domain #NUM!: all-empty slice or k outside [0, 1]
    let all_empty = FunctionArg::range(
        2,
        1,
        vec![CellValue::Empty, CellValue::Empty],
        ReferenceKind::Slice,
    );
    assert_eq!(
        pct.evaluate(
            &[
                all_empty.clone(),
                FunctionArg::Scalar(CellValue::Number(0.5))
            ],
            &ctx
        )
        .unwrap(),
        CellValue::Error(ExcelError::Num)
    );
    for bad_k in [-0.01, -1.0, 1.01, 2.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            pct.evaluate(
                &[
                    unsorted_1d.clone(),
                    FunctionArg::Scalar(CellValue::Number(bad_k))
                ],
                &ctx
            )
            .unwrap(),
            CellValue::Error(ExcelError::Num),
            "expected #NUM! for k={bad_k:?}"
        );
    }

    // 6. Error bubbling beats domain #NUM!: (all_empty, 1/0) -> #DIV/0!, (err_ref_range, -1) -> #REF!
    assert_eq!(
        pct.evaluate(
            &[
                all_empty,
                FunctionArg::Scalar(CellValue::Error(ExcelError::Div0))
            ],
            &ctx
        )
        .unwrap(),
        CellValue::Error(ExcelError::Div0)
    );
    let err_ref_range = FunctionArg::range(
        2,
        1,
        vec![CellValue::Number(10.0), CellValue::Error(ExcelError::Ref)],
        ReferenceKind::Slice,
    );
    assert_eq!(
        pct.evaluate(
            &[err_ref_range, FunctionArg::Scalar(CellValue::Number(-1.0))],
            &ctx
        )
        .unwrap(),
        CellValue::Error(ExcelError::Ref)
    );
    let all_empty_div0_expr =
        Expr::parse("PERCENTILE.INC(T[\"r1\"..\"r4\", \"val2\"], 1 / 0)").unwrap();
    assert_eq!(
        eval_expr(&all_empty_div0_expr, &origin, &values, &symbols, &registry).unwrap(),
        CellValue::Error(ExcelError::Div0)
    );

    // 7. Non-reference scalar in array fails BOTH Stage A and direct evaluate() with InvalidArgumentKind
    assert_eq!(
        registry.validate_expr(&Expr::parse("PERCENTILE.INC(10, 0.5)").unwrap()),
        Err(FunctionError::InvalidArgumentKind {
            function: "PERCENTILE.INC",
            expected: "range",
            found: "scalar",
        })
    );
    assert_eq!(
        pct.evaluate(
            &[
                FunctionArg::Scalar(CellValue::Number(10.0)),
                FunctionArg::Scalar(CellValue::Number(0.5))
            ],
            &ctx
        ),
        Err(FunctionError::InvalidArgumentKind {
            function: "PERCENTILE.INC",
            expected: "range",
            found: "scalar",
        })
    );

    // 8. Descriptor column, Text/Boolean, single-cell Empty, arity, omission rejected
    let desc_expr = Expr::parse("PERCENTILE.INC(T[\"r1\"..\"r4\", \"label\"], 0.5)").unwrap();
    let mut resolve_desc =
        |_: &f8_core::expr::TableRef| -> Result<Option<StaticRef>, &'static str> {
            Ok(Some(StaticRef {
                rows: 4,
                cols: 1,
                axis_role: AxisRole::Descriptor,
                elem_types: vec![Some(ValueType::Number); 4],
                cells: Vec::new(),
            }))
        };
    assert_eq!(
        registry.validate_expr_with_shapes(&desc_expr, &mut resolve_desc),
        Err(StageAError::Function(
            FunctionError::DescriptorReferenceNotAllowed {
                function: "PERCENTILE.INC",
                param: "array",
                position: 1,
            }
        ))
    );

    let single_empty_expr = Expr::parse("PERCENTILE.INC(T[\"empty\", \"val\"], 0.5)").unwrap();
    assert!(matches!(
        eval_expr(&single_empty_expr, &origin, &values, &symbols, &registry),
        Err(EvalError::Type {
            source: TypeError::EmptyArgument {
                function: "PERCENTILE.INC",
                param: "array",
                position: 1,
            },
            ..
        })
    ));

    let empty_k_expr =
        Expr::parse("PERCENTILE.INC(T[\"r1\"..\"r4\", \"val\"], T[\"empty\", \"val\"])").unwrap();
    assert!(matches!(
        eval_expr(&empty_k_expr, &origin, &values, &symbols, &registry),
        Err(EvalError::Type {
            source: TypeError::EmptyArgument {
                function: "PERCENTILE.INC",
                param: "k",
                position: 2,
            },
            ..
        })
    ));

    assert_eq!(
        registry.validate_expr(&Expr::parse("PERCENTILE.INC(T[\"r1\"..\"r4\", \"val\"])").unwrap()),
        Err(FunctionError::TooFewArguments {
            function: "PERCENTILE.INC",
            expected: 2,
            found: 1,
        })
    );
    assert_eq!(
        registry.validate_expr(
            &Expr::parse("PERCENTILE.INC(T[\"r1\"..\"r4\", \"val\"], 0.5, 1)").unwrap()
        ),
        Err(FunctionError::TooManyArguments {
            function: "PERCENTILE.INC",
            expected: 2,
            found: 3,
        })
    );
    assert_eq!(
        registry.validate_expr(
            &Expr::parse("PERCENTILE.INC(T[\"r1\"..\"r4\", \"val\"], TRUE)").unwrap()
        ),
        Err(FunctionError::Type(TypeError::InvalidArgumentType {
            function: "PERCENTILE.INC",
            param: "k",
            position: 2,
            expected: ValueType::Number,
            found: ValueType::Boolean,
        }))
    );
}

#[test]
fn test_scenario_6_norm_s_dist_cdf_pdf_tails_and_strict_boolean() {
    let registry = FunctionRegistry::standard();
    let dist = registry.lookup("NORM.S.DIST").unwrap();
    let ctx = MockEvalContext;
    let (symbols, origin, values) = make_eval_fixture();

    // 1. CDF accuracy across central, intermediate, and extreme tails
    let cdf_cases = [
        (0.0, 0.5),
        (1.959_963_984_540_05, 0.974_999_999_999_999_8),
        (-5.0, 2.866_515_718_791_933_3e-7),
        (-10.0, 7.619_853_024_160_475e-24),
        (-20.0, 2.753_624_118_606_156e-89),
        (-37.0, 5.725_571_222_523_926_6e-300),
        (-37.5, 4.605_353_009_581_954e-308),
        (8.0, 0.999_999_999_999_999_3),
    ];
    for (z, expected) in cdf_cases {
        let CellValue::Number(actual) = dist
            .evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(z)),
                    FunctionArg::Scalar(CellValue::Boolean(true)),
                ],
                &ctx,
            )
            .unwrap()
        else {
            panic!("expected numeric CDF for z={z}");
        };
        assert_rel_close(actual, expected, 1e-12, &format!("NORM.S.DIST({z}, TRUE)"));
    }

    // Exact symmetry around z = 0 across Region 1 (|x| <= 0.46875) and Region 2/3 transitions
    for z in [0.25, 0.6629, 0.6630, 1.0, 5.6568, 5.6569] {
        let CellValue::Number(pos) = dist
            .evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(z)),
                    FunctionArg::Scalar(CellValue::Boolean(true)),
                ],
                &ctx,
            )
            .unwrap()
        else {
            panic!("expected numeric CDF");
        };
        let CellValue::Number(neg) = dist
            .evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(-z)),
                    FunctionArg::Scalar(CellValue::Boolean(true)),
                ],
                &ctx,
            )
            .unwrap()
        else {
            panic!("expected numeric CDF");
        };
        assert!(
            ((pos + neg) - 1.0).abs() < 1e-15,
            "CDF symmetry failed at z={z}: pos={pos}, neg={neg}"
        );
    }

    // 2. CDF subnormal flush to exact +0.0 and upper saturation to exact 1.0
    for z in [-37.52, -38.0, -40.0, -1e308, -f64::MAX] {
        let res = dist
            .evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(z)),
                    FunctionArg::Scalar(CellValue::Boolean(true)),
                ],
                &ctx,
            )
            .unwrap();
        assert_eq!(res, CellValue::Number(0.0), "CDF flush z={z}");
        if let CellValue::Number(n) = res {
            assert_eq!(n.to_bits(), 0.0_f64.to_bits());
        }
    }
    for z in [10.0, 1e308, f64::MAX] {
        assert_eq!(
            dist.evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(z)),
                    FunctionArg::Scalar(CellValue::Boolean(true)),
                ],
                &ctx,
            )
            .unwrap(),
            CellValue::Number(1.0),
            "CDF saturation z={z}"
        );
    }

    // 3. PDF accuracy, subnormal flush, and overflow (#NUM!)
    let pdf_cases = [
        (0.0, 0.398_942_280_401_432_7),
        (1.0, 0.241_970_724_519_143_37),
        (-10.0, 7.694_598_626_706_42e-23),
        (37.0, 2.120_006_551_524_605_6e-298),
    ];
    for (z, expected) in pdf_cases {
        let CellValue::Number(actual) = dist
            .evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(z)),
                    FunctionArg::Scalar(CellValue::Boolean(false)),
                ],
                &ctx,
            )
            .unwrap()
        else {
            panic!("expected numeric PDF for z={z}");
        };
        assert_rel_close(actual, expected, 1e-12, &format!("NORM.S.DIST({z}, FALSE)"));
    }
    for z in [38.0, -38.0, 100.0] {
        let res = dist
            .evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(z)),
                    FunctionArg::Scalar(CellValue::Boolean(false)),
                ],
                &ctx,
            )
            .unwrap();
        assert_eq!(res, CellValue::Number(0.0), "PDF flush z={z}");
        if let CellValue::Number(n) = res {
            assert_eq!(n.to_bits(), 0.0_f64.to_bits());
        }
    }
    for z in [1e200, -1e200] {
        assert_eq!(
            dist.evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(z)),
                    FunctionArg::Scalar(CellValue::Boolean(false)),
                ],
                &ctx,
            )
            .unwrap(),
            CellValue::Error(ExcelError::Num),
            "PDF overflow z={z}"
        );
    }

    // 4. Left-to-right error bubbling
    for (formula, expected_err) in [
        ("NORM.S.DIST(1 / 0, NA())", ExcelError::Div0),
        ("NORM.S.DIST(0, NA())", ExcelError::Na),
        ("NORM.S.DIST(1e200, NA())", ExcelError::Na),
    ] {
        let expr = Expr::parse(formula).unwrap();
        assert_eq!(
            eval_expr(&expr, &origin, &values, &symbols, &registry).unwrap(),
            CellValue::Error(expected_err),
            "bubbling mismatch on '{formula}'"
        );
    }

    // 5. Stage A strict Boolean enforcement & arity/slice/Empty rejections
    for (bad_formula, expected_err) in [
        (
            "NORM.S.DIST(0, 1)",
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "NORM.S.DIST",
                param: "cumulative",
                position: 2,
                expected: ValueType::Boolean,
                found: ValueType::Number,
            }),
        ),
        (
            "NORM.S.DIST(0, 0)",
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "NORM.S.DIST",
                param: "cumulative",
                position: 2,
                expected: ValueType::Boolean,
                found: ValueType::Number,
            }),
        ),
        (
            "NORM.S.DIST(\"0\", TRUE)",
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "NORM.S.DIST",
                param: "z",
                position: 1,
                expected: ValueType::Number,
                found: ValueType::Text,
            }),
        ),
        (
            "NORM.S.DIST(0)",
            FunctionError::TooFewArguments {
                function: "NORM.S.DIST",
                expected: 2,
                found: 1,
            },
        ),
        (
            "NORM.S.DIST(0, TRUE, 1)",
            FunctionError::TooManyArguments {
                function: "NORM.S.DIST",
                expected: 2,
                found: 3,
            },
        ),
        (
            "NORM.S.DIST(0, _)",
            FunctionError::CannotOmitRequiredArgument {
                function: "NORM.S.DIST",
                param: "cumulative",
                position: 2,
            },
        ),
        (
            "NORM.S.DIST(T[\"r1\"..\"r2\", \"val\"], TRUE)",
            FunctionError::SliceInScalarContext { rows: 0, cols: 0 },
        ),
    ] {
        assert_eq!(
            registry.validate_expr(&Expr::parse(bad_formula).unwrap()),
            Err(expected_err),
            "Stage A mismatch on '{bad_formula}'"
        );
    }

    let empty_z_expr = Expr::parse("NORM.S.DIST(T[\"empty\", \"val\"], TRUE)").unwrap();
    assert!(matches!(
        eval_expr(&empty_z_expr, &origin, &values, &symbols, &registry),
        Err(EvalError::Type {
            source: TypeError::EmptyArgument {
                function: "NORM.S.DIST",
                param: "z",
                position: 1,
            },
            ..
        })
    ));
}

#[test]
fn test_scenario_7_norm_s_inv_wichura_parity_roundtrip_and_domain_bounds() {
    let registry = FunctionRegistry::standard();
    let inv = registry.lookup("NORM.S.INV").unwrap();
    let dist = registry.lookup("NORM.S.DIST").unwrap();
    let ctx = MockEvalContext;
    let (symbols, origin, values) = make_eval_fixture();

    // 1. Exact +0.0 at p == 0.5
    let mid = inv
        .evaluate(&[FunctionArg::Scalar(CellValue::Number(0.5))], &ctx)
        .unwrap();
    assert_eq!(mid, CellValue::Number(0.0));
    if let CellValue::Number(n) = mid {
        assert_eq!(n.to_bits(), 0.0_f64.to_bits());
    }

    // 2. Desktop Excel Wichura AS 241 parity across full domain (1e-307 .. 1 - 1e-16)
    let parity_cases = [
        (0.975, 1.959_963_984_540_053_6),
        (0.025, -1.959_963_984_540_053_8),
        (1e-6, -4.753_424_308_822_899),
        (1e-10, -6.361_340_902_404_056),
        (1e-15, -7.941_345_326_170_995),
        (1e-100, -21.273_453_560_965_32),
        (1e-300, -37.047_096_299_361_2),
        (1e-307, -37.479_332_564_321_57),
        (0.999_999_999_999_999, 7.941_444_487_415_977),
        (1.0 - 1e-16, 8.209_536_151_601_386),
    ];
    for (p, expected) in parity_cases {
        let CellValue::Number(actual) = inv
            .evaluate(&[FunctionArg::Scalar(CellValue::Number(p))], &ctx)
            .unwrap()
        else {
            panic!("expected numeric NORM.S.INV for p={p:?}");
        };
        assert_rel_close(actual, expected, 1e-14, &format!("NORM.S.INV({p:?})"));
    }

    // 3. Round-trip NORM.S.DIST(NORM.S.INV(p), TRUE) across [1e-12, 1 - 1e-12]
    for p in [
        1e-12,
        1e-9,
        1e-6,
        1e-3,
        0.01,
        0.05,
        0.25,
        0.5,
        0.75,
        0.95,
        0.99,
        1.0 - 1e-6,
        1.0 - 1e-12,
    ] {
        let CellValue::Number(z) = inv
            .evaluate(&[FunctionArg::Scalar(CellValue::Number(p))], &ctx)
            .unwrap()
        else {
            panic!("expected numeric z for p={p}");
        };
        let CellValue::Number(p_rt) = dist
            .evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(z)),
                    FunctionArg::Scalar(CellValue::Boolean(true)),
                ],
                &ctx,
            )
            .unwrap()
        else {
            panic!("expected numeric round-trip CDF for p={p}");
        };
        assert_rel_close(p_rt, p, 1e-12, &format!("round-trip p={p}"));
    }

    // 4. Domain bounds: p <= 0 or p >= 1 or non-finite -> #NUM!
    for bad_p in [
        0.0,
        -0.0,
        -0.1,
        -1e308,
        1.0,
        1.000_001,
        1e308,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert_eq!(
            inv.evaluate(&[FunctionArg::Scalar(CellValue::Number(bad_p))], &ctx)
                .unwrap(),
            CellValue::Error(ExcelError::Num),
            "expected #NUM! for NORM.S.INV({bad_p:?})"
        );
    }

    // 5. Error bubbling and Stage A / Empty rejections
    assert_eq!(
        eval_expr(
            &Expr::parse("NORM.S.INV(1 / 0)").unwrap(),
            &origin,
            &values,
            &symbols,
            &registry
        )
        .unwrap(),
        CellValue::Error(ExcelError::Div0)
    );
    for (bad_formula, expected_err) in [
        (
            "NORM.S.INV(\"0.5\")",
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "NORM.S.INV",
                param: "probability",
                position: 1,
                expected: ValueType::Number,
                found: ValueType::Text,
            }),
        ),
        (
            "NORM.S.INV(TRUE)",
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "NORM.S.INV",
                param: "probability",
                position: 1,
                expected: ValueType::Number,
                found: ValueType::Boolean,
            }),
        ),
        (
            "NORM.S.INV()",
            FunctionError::TooFewArguments {
                function: "NORM.S.INV",
                expected: 1,
                found: 0,
            },
        ),
        (
            "NORM.S.INV(0.5, 1)",
            FunctionError::TooManyArguments {
                function: "NORM.S.INV",
                expected: 1,
                found: 2,
            },
        ),
        (
            "NORM.S.INV(_)",
            FunctionError::CannotOmitRequiredArgument {
                function: "NORM.S.INV",
                param: "probability",
                position: 1,
            },
        ),
        (
            "NORM.S.INV(T[\"r1\"..\"r2\", \"val\"])",
            FunctionError::SliceInScalarContext { rows: 0, cols: 0 },
        ),
    ] {
        assert_eq!(
            registry.validate_expr(&Expr::parse(bad_formula).unwrap()),
            Err(expected_err),
            "Stage A mismatch on '{bad_formula}'"
        );
    }

    let empty_p_expr = Expr::parse("NORM.S.INV(T[\"empty\", \"val\"])").unwrap();
    assert!(matches!(
        eval_expr(&empty_p_expr, &origin, &values, &symbols, &registry),
        Err(EvalError::Type {
            source: TypeError::EmptyArgument {
                function: "NORM.S.INV",
                param: "probability",
                position: 1,
            },
            ..
        })
    ));
}

#[test]
fn test_scenario_8_black_scholes_greeks_var_and_openxml_xlfn_emission() {
    // Table 1: Black-Scholes option pricing & Greeks
    let mut bsm = TableSpec::new("BSM", "Black-Scholes Option Pricing");
    bsm.columns.push(ColumnSpec::descriptor("item", "Metric"));
    bsm.columns
        .push(ColumnSpec::new("val").with_header("Value"));

    bsm.rows.push(
        RowSpec::new("spot")
            .with_cell("item", "Spot Price (S)")
            .with_cell("val", 100.0),
    );
    bsm.rows.push(
        RowSpec::new("strike")
            .with_cell("item", "Strike Price (K)")
            .with_cell("val", 105.0),
    );
    bsm.rows.push(
        RowSpec::new("rate")
            .with_cell("item", "Risk-Free Rate (r)")
            .with_cell("val", 0.05),
    );
    bsm.rows.push(
        RowSpec::new("vol")
            .with_cell("item", "Volatility (sigma)")
            .with_cell("val", 0.20),
    );
    bsm.rows.push(
        RowSpec::new("tenor")
            .with_cell("item", "Time to Expiry (T)")
            .with_cell("val", 1.0),
    );
    bsm.rows.push(
        RowSpec::new("d1")
            .with_cell("item", "d1")
            .with_cell(
                "val",
                CellInput::formula(
                    "(LN(BSM[\"spot\", @col] / BSM[\"strike\", @col]) + (BSM[\"rate\", @col] + 0.5 * BSM[\"vol\", @col] ^ 2) * BSM[\"tenor\", @col]) / (BSM[\"vol\", @col] * BSM[\"tenor\", @col] ^ 0.5)",
                ),
            ),
    );
    bsm.rows
        .push(RowSpec::new("d2").with_cell("item", "d2").with_cell(
            "val",
            CellInput::formula(
                "BSM[\"d1\", @col] - BSM[\"vol\", @col] * BSM[\"tenor\", @col] ^ 0.5",
            ),
        ));
    bsm.rows.push(
        RowSpec::new("call")
            .with_cell("item", "European Call Price")
            .with_cell(
                "val",
                CellInput::formula(
                    "BSM[\"spot\", @col] * NORM.S.DIST(BSM[\"d1\", @col], TRUE) - BSM[\"strike\", @col] * EXP(-BSM[\"rate\", @col] * BSM[\"tenor\", @col]) * NORM.S.DIST(BSM[\"d2\", @col], TRUE)",
                ),
            ),
    );
    bsm.rows.push(
        RowSpec::new("put")
            .with_cell("item", "European Put Price")
            .with_cell(
                "val",
                CellInput::formula(
                    "BSM[\"strike\", @col] * EXP(-BSM[\"rate\", @col] * BSM[\"tenor\", @col]) * NORM.S.DIST(-BSM[\"d2\", @col], TRUE) - BSM[\"spot\", @col] * NORM.S.DIST(-BSM[\"d1\", @col], TRUE)",
                ),
            ),
    );
    bsm.rows.push(
        RowSpec::new("delta")
            .with_cell("item", "Call Delta")
            .with_cell(
                "val",
                CellInput::formula("NORM.S.DIST(BSM[\"d1\", @col], TRUE)"),
            ),
    );
    bsm.rows.push(
        RowSpec::new("gamma")
            .with_cell("item", "Gamma")
            .with_cell(
                "val",
                CellInput::formula(
                    "NORM.S.DIST(BSM[\"d1\", @col], FALSE) / (BSM[\"spot\", @col] * BSM[\"vol\", @col] * BSM[\"tenor\", @col] ^ 0.5)",
                ),
            ),
    );
    bsm.rows.push(
        RowSpec::new("vega")
            .with_cell("item", "Vega")
            .with_cell(
                "val",
                CellInput::formula(
                    "BSM[\"spot\", @col] * NORM.S.DIST(BSM[\"d1\", @col], FALSE) * BSM[\"tenor\", @col] ^ 0.5",
                ),
            ),
    );

    // Table 2: Portfolio Returns & 95% Parametric / Empirical VaR
    let mut risk = TableSpec::new("Risk", "Return Distribution & 95% VaR");
    risk.columns.push(ColumnSpec::descriptor("item", "Series"));
    risk.columns
        .push(ColumnSpec::new("ret").with_header("Return"));

    for (idx, r) in [
        ("m1", -0.042),
        ("m2", -0.015),
        ("m3", 0.008),
        ("m4", 0.021),
        ("m5", -0.028),
        ("m6", 0.035),
        ("m7", 0.012),
        ("m8", -0.005),
        ("m9", 0.018),
        ("m10", 0.026),
    ] {
        risk.rows
            .push(RowSpec::new(idx).with_cell("item", idx).with_cell("ret", r));
    }
    risk.rows.push(
        RowSpec::new("median_ret")
            .with_cell("item", "Median Return")
            .with_cell(
                "ret",
                CellInput::formula("MEDIAN(Risk[\"m1\"..\"m10\", @col])"),
            ),
    );
    risk.rows.push(
        RowSpec::new("vol_ret")
            .with_cell("item", "Sample Volatility")
            .with_cell(
                "ret",
                CellInput::formula("STDEV.S(Risk[\"m1\"..\"m10\", @col])"),
            ),
    );
    risk.rows.push(
        RowSpec::new("emp_var95")
            .with_cell("item", "Empirical 95% VaR")
            .with_cell(
                "ret",
                CellInput::formula("-PERCENTILE.INC(Risk[\"m1\"..\"m10\", @col], 0.05)"),
            ),
    );
    risk.rows.push(
        RowSpec::new("param_var95")
            .with_cell("item", "Parametric 95% VaR")
            .with_cell(
                "ret",
                CellInput::formula(
                    "-(AVERAGE(Risk[\"m1\"..\"m10\", @col]) + NORM.S.INV(0.05) * Risk[\"vol_ret\", @col])",
                ),
            ),
    );

    let manifest = ProjectManifest {
        model_name: "BsmAndVar".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "Analytics".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: true,
            layout: Default::default(),
            print: None,
            bands: SheetSpec::stacked_bands([TableId::from("BSM"), TableId::from("Risk")]),
        }],
    };

    let compiled = Compiler::compile(&manifest, &[bsm, risk]).expect("BSM/VaR model must compile");
    assert!(compiled.errors().is_empty());

    let get_num = |table: &str, row: &str, col: &str| -> f64 {
        match compiled
            .cell_value(&TableId::from(table), &RowId::from(row), &ColId::from(col))
            .unwrap()
        {
            CellValue::Number(v) => v,
            other @ (CellValue::Text(_)
            | CellValue::Boolean(_)
            | CellValue::Empty
            | CellValue::Error(_)) => {
                panic!("expected numeric value at {table}[{row}, {col}], got {other:?}")
            }
        }
    };

    // Put-Call Parity: C - P = S - K * exp(-r * T) to 1e-12
    let call = get_num("BSM", "call", "val");
    let put = get_num("BSM", "put", "val");
    let expected_diff = 100.0 - 105.0 * (-0.05_f64).exp();
    assert!(
        ((call - put) - expected_diff).abs() < 1e-12,
        "Put-Call parity failed: C-P={}, S-K*e^(-rT)={expected_diff}",
        call - put
    );

    // Known analytical Black-Scholes benchmark values for S=100, K=105, r=5%, sigma=20%, T=1
    assert_rel_close(call, 8.021_352_235_143_176, 1e-12, "BSM Call");
    assert_rel_close(put, 7.900_441_807_718_153, 1e-12, "BSM Put");
    assert_rel_close(
        get_num("BSM", "delta", "val"),
        0.542_228_333_584_805_3,
        1e-12,
        "BSM Delta",
    );
    assert_rel_close(
        get_num("BSM", "gamma", "val"),
        0.019_835_261_904_213_263,
        1e-12,
        "BSM Gamma",
    );
    assert_rel_close(
        get_num("BSM", "vega", "val"),
        39.670_523_808_426_53,
        1e-12,
        "BSM Vega",
    );

    // Portfolio statistics & VaR sanity checks
    assert_rel_close(
        get_num("Risk", "median_ret", "ret"),
        0.01,
        1e-12,
        "Median Return",
    );
    assert_rel_close(
        get_num("Risk", "emp_var95", "ret"),
        0.0357,
        1e-12,
        "Empirical 95% VaR",
    );
    assert_rel_close(
        get_num("Risk", "vol_ret", "ret"),
        0.024_904_261_125_803_8,
        1e-12,
        "Sample Volatility",
    );
    assert_rel_close(
        get_num("Risk", "param_var95", "ret"),
        0.037_963_864_239_324_94,
        1e-12,
        "Parametric 95% VaR",
    );

    // Pass 6a canonical formulas contain NO _xlfn. prefix
    for (table, row, col, expected_fn) in [
        ("BSM", "call", "val", "NORM.S.DIST("),
        ("Risk", "median_ret", "ret", "MEDIAN("),
        ("Risk", "vol_ret", "ret", "STDEV.S("),
        ("Risk", "emp_var95", "ret", "PERCENTILE.INC("),
        ("Risk", "param_var95", "ret", "NORM.S.INV("),
    ] {
        let card = compiled
            .inspect_cell(&TableId::from(table), &RowId::from(row), &ColId::from(col))
            .unwrap();
        let f = card.excel_formula.as_deref().unwrap();
        assert!(f.contains(expected_fn), "expected {expected_fn} in {f}");
        assert!(
            !f.contains("_xlfn."),
            "Pass 6a canonical formula must not contain _xlfn.: {f}"
        );
    }

    // Pass 6b OpenXML emission applies _xlfn. to all 4 future functions, not MEDIAN, with zero dynamic-array metadata
    let buffer = compiled
        .emit_workbook(&EmissionOptions::default())
        .expect("emit workbook");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&buffer)).unwrap();
    assert!(
        archive.by_name("xl/metadata.xml").is_err(),
        "future type-0 statistical functions must not create dynamic-array xl/metadata.xml"
    );
    let mut sheet_xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut sheet_xml)
        .unwrap();

    for prefixed in [
        "_xlfn.STDEV.S(",
        "_xlfn.PERCENTILE.INC(",
        "_xlfn.NORM.S.DIST(",
        "_xlfn.NORM.S.INV(",
    ] {
        assert!(
            sheet_xml.contains(prefixed),
            "expected Pass 6b OpenXML future-function prefix '{prefixed}'"
        );
    }
    assert!(
        sheet_xml.contains("MEDIAN(") && !sheet_xml.contains("_xlfn.MEDIAN"),
        "MEDIAN must remain unprefixed in Pass 6b OpenXML"
    );
    assert!(
        !sheet_xml.contains("cm=\""),
        "must not emit dynamic-array cell metadata attributes"
    );
}
