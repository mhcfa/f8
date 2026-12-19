#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use f8_core::compiler::eval::eval_expr;
use f8_core::compiler::ir::id::CellId;
use f8_core::compiler::ir::symbol::SymbolTable;
use f8_core::expr::ast::Expr;
use f8_core::functions::traits::{
    EmptyPolicy, EvalContext, FunctionArg, ParamKind, ParamRequirement, ParamType, ReferenceKind,
    ValidationPolicy, VariadicRule,
};
use f8_core::functions::{FunctionCategory, FunctionError, FunctionRegistry};
use f8_core::model::id::{SheetId, TableId};
use f8_core::model::table::{AxisRole, ColumnSpec, RowSpec, TableSpec};
use f8_core::value::{CellValue, ExcelError, TypeError, ValueType};
use indexmap::IndexMap;

fn eval_str(
    formula: &str,
    symbols: &SymbolTable,
    values: &IndexMap<CellId, CellValue>,
    registry: &FunctionRegistry,
    origin: &CellId,
) -> CellValue {
    let expr = Expr::parse(formula).expect("valid formula");
    eval_expr(&expr, origin, values, symbols, registry).expect("eval successfully")
}

/// Dummy mock evaluation context for direct unit testing of ExcelFunction::evaluate.
struct MockContext;

impl EvalContext for MockContext {
    fn eval_expr(
        &self,
        _expr: &f8_core::expr::ast::Expr,
    ) -> Result<CellValue, f8_core::functions::error::FunctionError> {
        Ok(CellValue::Empty)
    }
}

#[test]
fn test_scenario_1_registration_and_metadata() {
    let registry = FunctionRegistry::standard();
    assert_eq!(registry.len(), 45);

    let financial_names = [
        "NPV", "XNPV", "IRR", "XIRR", "PMT", "PV", "FV", "NPER", "RATE",
    ];
    for name in financial_names {
        let func = registry
            .lookup(name)
            .unwrap_or_else(|| panic!("Function {name} must be registered"));
        assert_eq!(func.name(), name);
        assert_eq!(func.category(), FunctionCategory::Financial);
    }

    let registered_financial: Vec<&str> = registry
        .iter()
        .filter(|(_, f)| f.category() == FunctionCategory::Financial)
        .map(|(name, _)| name)
        .collect();
    assert_eq!(registered_financial, financial_names);

    for retired in [
        "IPMT", "ipmt", "PPMT", "ppmt", "CUMIPMT", "cumipmt", "CUMPRINC", "cumprinc", "EFFECT",
        "effect", "NOMINAL", "nominal",
    ] {
        assert!(
            registry.lookup(retired).is_none(),
            "{retired} must not be registered"
        );
    }

    let npv = registry.lookup("NPV").unwrap();
    assert_eq!(npv.min_args(), 2);
    assert_eq!(npv.max_args(), None);

    let xnpv = registry.lookup("XNPV").unwrap();
    assert_eq!(xnpv.min_args(), 3);
    assert_eq!(xnpv.max_args(), Some(3));

    let irr = registry.lookup("IRR").unwrap();
    assert_eq!(irr.min_args(), 1);
    assert_eq!(irr.max_args(), Some(2));

    let xirr = registry.lookup("XIRR").unwrap();
    assert_eq!(xirr.min_args(), 2);
    assert_eq!(xirr.max_args(), Some(3));

    struct TvmFnSpec {
        name: &'static str,
        min_args: usize,
        max_args: usize,
        params: &'static [(&'static str, Option<f64>)],
    }

    let tvm_specs = [
        TvmFnSpec {
            name: "PMT",
            min_args: 3,
            max_args: 5,
            params: &[
                ("rate", None),
                ("nper", None),
                ("pv", None),
                ("fv", Some(0.0)),
                ("type", Some(0.0)),
            ],
        },
        TvmFnSpec {
            name: "PV",
            min_args: 3,
            max_args: 5,
            params: &[
                ("rate", None),
                ("nper", None),
                ("pmt", None),
                ("fv", Some(0.0)),
                ("type", Some(0.0)),
            ],
        },
        TvmFnSpec {
            name: "FV",
            min_args: 3,
            max_args: 5,
            params: &[
                ("rate", None),
                ("nper", None),
                ("pmt", None),
                ("pv", Some(0.0)),
                ("type", Some(0.0)),
            ],
        },
        TvmFnSpec {
            name: "NPER",
            min_args: 3,
            max_args: 5,
            params: &[
                ("rate", None),
                ("pmt", None),
                ("pv", None),
                ("fv", Some(0.0)),
                ("type", Some(0.0)),
            ],
        },
        TvmFnSpec {
            name: "RATE",
            min_args: 3,
            max_args: 6,
            params: &[
                ("nper", None),
                ("pmt", None),
                ("pv", None),
                ("fv", Some(0.0)),
                ("type", Some(0.0)),
                ("guess", Some(0.10)),
            ],
        },
    ];

    for spec in tvm_specs {
        let name = spec.name;
        let func = registry.lookup(name).unwrap();
        assert_eq!(func.min_args(), spec.min_args, "{name} min_args");
        assert_eq!(func.max_args(), Some(spec.max_args), "{name} max_args");
        assert_eq!(func.return_type(), Some(ValueType::Number), "{name} return");
        assert_eq!(func.variadic_rule(), VariadicRule::None, "{name} variadic");
        assert_eq!(
            func.validation_policy(),
            ValidationPolicy::Standard,
            "{name} policy"
        );
        assert_eq!(func.parameters().len(), spec.params.len());
        for (param, &(p_name, p_default)) in func.parameters().iter().zip(spec.params) {
            assert_eq!(param.name, p_name, "{name} param name");
            assert_eq!(param.kind, ParamKind::Scalar, "{name}.{p_name} kind");
            assert_eq!(param.param_type, ParamType::Number, "{name}.{p_name} type");
            assert_eq!(
                param.empty_policy,
                EmptyPolicy::Forbid,
                "{name}.{p_name} empty_policy"
            );
            let expected_req = match p_default {
                None => ParamRequirement::Required,
                Some(v) => ParamRequirement::OptionalWithDefault(CellValue::Number(v)),
            };
            assert_eq!(param.requirement, expected_req, "{name}.{p_name} req");
        }
    }
}

#[test]
fn test_scenario_2_npv_periodic_discounting() {
    let registry = FunctionRegistry::standard();
    let npv_func = registry.lookup("NPV").unwrap();
    let ctx = MockContext;

    // Classic periodic cash flows starting at t=1:
    // Rate = 0.10, CFs = [-10000, 3000, 4200, 6800]
    // NPV = -10000/1.1 + 3000/1.1^2 + 4200/1.1^3 + 6800/1.1^4 = 1188.44341
    let args = vec![
        FunctionArg::Scalar(CellValue::Number(0.10)),
        FunctionArg::Scalar(CellValue::Number(-10000.0)),
        FunctionArg::Scalar(CellValue::Number(3000.0)),
        FunctionArg::Scalar(CellValue::Number(4200.0)),
        FunctionArg::Scalar(CellValue::Number(6800.0)),
    ];
    let res = npv_func.evaluate(&args, &ctx).unwrap();
    if let CellValue::Number(val) = res {
        assert!((val - 1188.44341).abs() < 1e-4, "NPV result was {val}");
    } else {
        panic!("Expected Number, got {res:?}");
    }

    // Clean numeric Measure slice succeeds
    let range_args = vec![
        FunctionArg::Scalar(CellValue::Number(0.10)),
        FunctionArg::range(
            4,
            1,
            vec![
                CellValue::Number(-10000.0),
                CellValue::Number(3000.0),
                CellValue::Number(4200.0),
                CellValue::Number(6800.0),
            ],
            ReferenceKind::Slice,
        ),
    ];
    let range_res = npv_func.evaluate(&range_args, &ctx).unwrap();
    if let CellValue::Number(val) = range_res {
        assert!((val - 1188.44341).abs() < 1e-4);
    } else {
        panic!("Expected Number, got {range_res:?}");
    }

    // Text or Boolean in range or scalar fails in Pass 4a with InvalidArgumentType
    for (formula, found_type) in [
        ("NPV(0.10, \"bad\")", ValueType::Text),
        ("NPV(0.10, TRUE)", ValueType::Boolean),
    ] {
        assert_eq!(
            registry.validate_expr(&Expr::parse(formula).unwrap()),
            Err(FunctionError::Type(TypeError::InvalidArgumentType {
                function: "NPV",
                param: "value1",
                position: 2,
                expected: ValueType::Number,
                found: found_type,
            }))
        );
    }
    let npv_slice_expr = Expr::parse("NPV(0.10, T[\"r1\"..\"r2\", \"val\"])").unwrap();
    let mut resolve_npv_bad =
        |_: &f8_core::expr::TableRef| -> Result<Option<f8_core::functions::StaticRef>, &'static str> {
            Ok(Some(f8_core::functions::StaticRef {
                rows: 2,
                cols: 1,
                axis_role: AxisRole::Measure,
                elem_types: vec![Some(ValueType::Number), Some(ValueType::Text)],
                cells: Vec::new(),
            }))
        };
    assert_eq!(
        registry.validate_expr_with_shapes(&npv_slice_expr, &mut resolve_npv_bad),
        Err(f8_core::functions::StageAError::Function(
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "NPV",
                param: "value1",
                position: 2,
                expected: ValueType::Number,
                found: ValueType::Text,
            })
        ))
    );

    // Descriptor range fails statically with DescriptorReferenceNotAllowed
    let npv_desc_expr =
        f8_core::expr::Expr::parse("NPV(0.10, T[\"r1\"..\"r2\", \"desc\"])").unwrap();
    let mut resolve_npv_desc =
        |_: &f8_core::expr::TableRef| -> Result<Option<f8_core::functions::StaticRef>, &'static str> {
            Ok(Some(f8_core::functions::StaticRef {
                rows: 2,
                cols: 1,
                axis_role: AxisRole::Descriptor,
                elem_types: vec![Some(ValueType::Number); 2],
                cells: Vec::new(),
            }))
        };
    assert_eq!(
        registry.validate_expr_with_shapes(&npv_desc_expr, &mut resolve_npv_desc),
        Err(f8_core::functions::StageAError::Function(
            FunctionError::DescriptorReferenceNotAllowed {
                function: "NPV",
                param: "value1",
                position: 2,
            }
        ))
    );

    // Rate = -1.0 with non-zero cash flows returns #DIV/0!
    let div0_args = vec![
        FunctionArg::Scalar(CellValue::Number(-1.0)),
        FunctionArg::Scalar(CellValue::Number(100.0)),
    ];
    assert_eq!(
        npv_func.evaluate(&div0_args, &ctx).unwrap(),
        CellValue::Error(ExcelError::Div0)
    );

    // Rate = -1.0 returns #DIV/0! even with zero cash flows
    let zero_args = vec![
        FunctionArg::Scalar(CellValue::Number(-1.0)),
        FunctionArg::Scalar(CellValue::Number(0.0)),
    ];
    assert_eq!(
        npv_func.evaluate(&zero_args, &ctx).unwrap(),
        CellValue::Error(ExcelError::Div0)
    );
}

#[test]
fn test_scenario_3_xnpv_non_periodic_discounting() {
    let registry = FunctionRegistry::standard();
    let xnpv_func = registry.lookup("XNPV").unwrap();
    let ctx = MockContext;

    // Rate = 0.09, Values = [-10000, 2750, 4250, 5000], Dates = [45292, 45383, 45475, 45657] (2024-01-01 to 2024-12-31)
    let d0 = 45292.0;
    let d1 = 45383.0; // 91 days
    let d2 = 45475.0; // 183 days
    let d3 = 45657.0; // 365 days
    let expected = -10000.0
        + 2750.0 / (1.09_f64).powf(91.0 / 365.0)
        + 4250.0 / (1.09_f64).powf(183.0 / 365.0)
        + 5000.0 / (1.09_f64).powf(365.0 / 365.0);

    let args = vec![
        FunctionArg::Scalar(CellValue::Number(0.09)),
        FunctionArg::range(
            4,
            1,
            vec![
                CellValue::Number(-10000.0),
                CellValue::Number(2750.0),
                CellValue::Number(4250.0),
                CellValue::Number(5000.0),
            ],
            ReferenceKind::Slice,
        ),
        FunctionArg::range(
            4,
            1,
            vec![
                CellValue::Number(d0),
                CellValue::Number(d1),
                CellValue::Number(d2),
                CellValue::Number(d3),
            ],
            ReferenceKind::Slice,
        ),
    ];
    let res = xnpv_func.evaluate(&args, &ctx).unwrap();
    if let CellValue::Number(val) = res {
        assert!(
            (val - expected).abs() < 1e-4,
            "XNPV was {val}, expected {expected}"
        );
    } else {
        panic!("Expected Number, got {res:?}");
    }

    // Rate <= 0.0 returns #NUM! (matching Excel's XNPV non-positive rate guard)
    for non_positive_rate in [0.0, -1e-9, -0.05, -1.0, -2.0] {
        let bad_rate_args = vec![
            FunctionArg::Scalar(CellValue::Number(non_positive_rate)),
            args[1].clone(),
            args[2].clone(),
        ];
        assert_eq!(
            xnpv_func.evaluate(&bad_rate_args, &ctx).unwrap(),
            CellValue::Error(ExcelError::Num),
            "expected #NUM! for XNPV rate = {non_positive_rate}"
        );
    }

    // Mismatched vector lengths and 2D slices fail statically in validate_expr_with_shapes
    let xnpv_shape_expr =
        f8_core::expr::Expr::parse("XNPV(0.09, T[\"v1\"..\"v2\", @col], T[\"d1\", @col])").unwrap();
    let mut resolve_xnpv_len =
        |r: &f8_core::expr::TableRef| -> Result<Option<f8_core::functions::StaticRef>, &'static str> {
            let rows = if matches!(r.row, f8_core::expr::RowSelector::Range(_, _)) {
                2
            } else {
                1
            };
            Ok(Some(f8_core::functions::StaticRef {
                rows,
                cols: 1,
                axis_role: AxisRole::Measure,
                elem_types: vec![Some(ValueType::Number); rows],
                cells: Vec::new(),
            }))
        };
    assert_eq!(
        registry.validate_expr_with_shapes(&xnpv_shape_expr, &mut resolve_xnpv_len),
        Err(f8_core::functions::StageAError::Function(
            FunctionError::LengthMismatch {
                function: "XNPV",
                expected: 2,
                found: 1,
            }
        ))
    );

    let mut resolve_xnpv_2d =
        |_: &f8_core::expr::TableRef| -> Result<Option<f8_core::functions::StaticRef>, &'static str> {
            Ok(Some(f8_core::functions::StaticRef {
                rows: 2,
                cols: 2,
                axis_role: AxisRole::Measure,
                elem_types: vec![Some(ValueType::Number); 4],
                cells: Vec::new(),
            }))
        };
    assert_eq!(
        registry.validate_expr_with_shapes(&xnpv_shape_expr, &mut resolve_xnpv_2d),
        Err(f8_core::functions::StageAError::Function(
            FunctionError::ExpectedOneDimensionalSlice {
                function: "XNPV",
                param: "values",
                rows: 2,
                cols: 2,
            }
        ))
    );

    // OOB dates return #NUM!
    assert_eq!(
        xnpv_func.evaluate(
            &[
                FunctionArg::Scalar(CellValue::Number(0.09)),
                FunctionArg::range(
                    2,
                    1,
                    vec![CellValue::Number(d0), CellValue::Number(d1)],
                    ReferenceKind::Slice,
                ),
                FunctionArg::range(
                    2,
                    1,
                    vec![CellValue::Number(-1000.0), CellValue::Number(1100.0)],
                    ReferenceKind::Slice,
                ),
            ],
            &ctx,
        ),
        Ok(CellValue::Error(ExcelError::Num))
    );

    // Out-of-order date (di < d0) returns #NUM!
    let out_of_order_args = vec![
        FunctionArg::Scalar(CellValue::Number(0.09)),
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(-1000.0), CellValue::Number(1000.0)],
            ReferenceKind::Slice,
        ),
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(d1), CellValue::Number(d0)],
            ReferenceKind::Slice,
        ),
    ];
    assert_eq!(
        xnpv_func.evaluate(&out_of_order_args, &ctx).unwrap(),
        CellValue::Error(ExcelError::Num)
    );

    // Date serial truncation (fractional timestamps truncate to integer days)
    let trunc_dates = vec![
        FunctionArg::Scalar(CellValue::Number(0.09)),
        args[1].clone(),
        FunctionArg::range(
            4,
            1,
            vec![
                CellValue::Number(d0 + 0.5),
                CellValue::Number(d1 + 0.25),
                CellValue::Number(d2 + 0.75),
                CellValue::Number(d3 + 0.9),
            ],
            ReferenceKind::Slice,
        ),
    ];
    let trunc_res = xnpv_func.evaluate(&trunc_dates, &ctx).unwrap();
    if let CellValue::Number(val) = trunc_res {
        assert!((val - expected).abs() < 1e-4);
    } else {
        panic!("Expected Number, got {trunc_res:?}");
    }

    // Direct evaluate arity and slice-length guards on XNPV
    assert_eq!(
        xnpv_func.evaluate(&args[..2], &ctx),
        Err(FunctionError::TooFewArguments {
            function: "XNPV",
            expected: 3,
            found: 2,
        })
    );
    assert_eq!(
        xnpv_func.evaluate(
            &[
                FunctionArg::Scalar(CellValue::Number(0.09)),
                args[1].clone(),
                FunctionArg::range(0, 0, vec![], ReferenceKind::Slice),
            ],
            &ctx,
        ),
        Err(FunctionError::LengthMismatch {
            function: "XNPV",
            expected: 4,
            found: 0,
        })
    );
    assert_eq!(
        xnpv_func.evaluate(
            &[
                FunctionArg::Scalar(CellValue::Number(0.09)),
                FunctionArg::range(0, 0, vec![], ReferenceKind::Slice),
                FunctionArg::range(0, 0, vec![], ReferenceKind::Slice),
            ],
            &ctx,
        ),
        Ok(CellValue::Error(ExcelError::Num))
    );
}

#[test]
fn test_scenario_4_irr_periodic_solver() {
    let registry = FunctionRegistry::standard();
    let irr_func = registry.lookup("IRR").unwrap();
    let ctx = MockContext;

    // Standard cash flows: [-10000, 3000, 4200, 6800]
    // Target rate is approximately 16.34% (0.1634)
    let args = vec![FunctionArg::range(
        4,
        1,
        vec![
            CellValue::Number(-10000.0),
            CellValue::Number(3000.0),
            CellValue::Number(4200.0),
            CellValue::Number(6800.0),
        ],
        ReferenceKind::Slice,
    )];
    let res = irr_func.evaluate(&args, &ctx).unwrap();
    if let CellValue::Number(rate) = res {
        assert!((rate - 0.1634).abs() < 1e-3, "IRR was {rate}");
        // Verify that NPV at this rate is zero:
        let npv = -10000.0
            + 3000.0 / (1.0 + rate)
            + 4200.0 / (1.0 + rate).powi(2)
            + 6800.0 / (1.0 + rate).powi(3);
        assert!(npv.abs() < 1e-4, "NPV at IRR was {npv}");
    } else {
        panic!("Expected Number, got {res:?}");
    }

    // All positive cash flows -> #NUM!
    let all_pos = vec![FunctionArg::range(
        3,
        1,
        vec![
            CellValue::Number(100.0),
            CellValue::Number(200.0),
            CellValue::Number(300.0),
        ],
        ReferenceKind::Slice,
    )];
    assert_eq!(
        irr_func.evaluate(&all_pos, &ctx).unwrap(),
        CellValue::Error(ExcelError::Num)
    );

    // All negative cash flows -> #NUM!
    let all_neg = vec![FunctionArg::range(
        3,
        1,
        vec![
            CellValue::Number(-1000.0 / 10.0),
            CellValue::Number(-200.0),
            CellValue::Number(-300.0),
        ],
        ReferenceKind::Slice,
    )];
    assert_eq!(
        irr_func.evaluate(&all_neg, &ctx).unwrap(),
        CellValue::Error(ExcelError::Num)
    );

    // Fewer than 2 cash flows -> #NUM!
    let too_few = vec![FunctionArg::range(
        1,
        1,
        vec![CellValue::Number(-1000.0)],
        ReferenceKind::Slice,
    )];
    assert_eq!(
        irr_func.evaluate(&too_few, &ctx).unwrap(),
        CellValue::Error(ExcelError::Num)
    );

    // guess <= -1.0 returns #NUM! (matching live Excel and PMT/XNPV rate domain handling)
    for bad_guess in [-1.0, -1.5, -100.0] {
        let bad_guess_args = vec![
            args[0].clone(),
            FunctionArg::Scalar(CellValue::Number(bad_guess)),
        ];
        assert_eq!(
            irr_func.evaluate(&bad_guess_args, &ctx).unwrap(),
            CellValue::Error(ExcelError::Num),
            "expected #NUM! for IRR guess = {bad_guess}"
        );
    }

    // Runtime ExcelError in `guess` bubbles before sign-alternation `#NUM!`
    let guess_err_args = vec![
        all_pos[0].clone(),
        FunctionArg::Scalar(CellValue::Error(ExcelError::Div0)),
    ];
    assert_eq!(
        irr_func.evaluate(&guess_err_args, &ctx).unwrap(),
        CellValue::Error(ExcelError::Div0)
    );

    // 30-year monthly mortgage ([-100_000] + [600; 360]) converges from default guess = 0.10
    let mut mortgage_cfs = vec![CellValue::Number(-100_000.0)];
    mortgage_cfs.extend(std::iter::repeat_n(CellValue::Number(600.0), 360));
    let mortgage_args = vec![FunctionArg::range(
        361,
        1,
        mortgage_cfs,
        ReferenceKind::Slice,
    )];
    let mortgage_res = irr_func.evaluate(&mortgage_args, &ctx).unwrap();
    if let CellValue::Number(rate) = mortgage_res {
        assert!(
            (rate - 0.005_005_825_006_762_407).abs() < 1e-12,
            "30y monthly mortgage IRR was {rate}"
        );
    } else {
        panic!("Expected Number, got {mortgage_res:?}");
    }

    // Leading-zero cash flows with extreme guess = 1e160 find true root 0.10 rather than overflow 0.0
    let lead_zero_args = vec![
        FunctionArg::range(
            4,
            1,
            vec![
                CellValue::Number(0.0),
                CellValue::Number(0.0),
                CellValue::Number(-100.0),
                CellValue::Number(110.0),
            ],
            ReferenceKind::Slice,
        ),
        FunctionArg::Scalar(CellValue::Number(1e160)),
    ];
    if let CellValue::Number(rate) = irr_func.evaluate(&lead_zero_args, &ctx).unwrap() {
        assert!((rate - 0.10).abs() < 1e-12, "Leading-zero IRR was {rate}");
    } else {
        panic!("Expected Number for leading-zero IRR");
    }

    // Multi-root cash flows [-1600, 10000, -10000] select root nearest guess (0.25 vs 4.0)
    let multi_root_slice = FunctionArg::range(
        3,
        1,
        vec![
            CellValue::Number(-1600.0),
            CellValue::Number(10_000.0),
            CellValue::Number(-10_000.0),
        ],
        ReferenceKind::Slice,
    );
    if let CellValue::Number(low_root) = irr_func
        .evaluate(std::slice::from_ref(&multi_root_slice), &ctx)
        .unwrap()
    {
        assert!((low_root - 0.25).abs() < 1e-12);
    } else {
        panic!("Expected low IRR root 0.25");
    }
    if let CellValue::Number(high_root) = irr_func
        .evaluate(
            &[
                multi_root_slice,
                FunctionArg::Scalar(CellValue::Number(3.0)),
            ],
            &ctx,
        )
        .unwrap()
    {
        assert!((high_root - 4.0).abs() < 1e-12);
    } else {
        panic!("Expected high IRR root 4.0");
    }

    // Rootless sign-alternating cash flows return #NUM!
    for rootless in [
        vec![
            CellValue::Number(100.0),
            CellValue::Number(-10.0),
            CellValue::Number(100.0),
        ],
        vec![
            CellValue::Number(-100.0),
            CellValue::Number(50.0),
            CellValue::Number(-100.0),
        ],
    ] {
        let rootless_args = vec![FunctionArg::range(3, 1, rootless, ReferenceKind::Slice)];
        assert_eq!(
            irr_func.evaluate(&rootless_args, &ctx).unwrap(),
            CellValue::Error(ExcelError::Num)
        );
    }

    // Severe-loss salvage schedule [-1_000_000, 1] converges to -0.999999
    let salvage_slice = FunctionArg::range(
        2,
        1,
        vec![CellValue::Number(-1_000_000.0), CellValue::Number(1.0)],
        ReferenceKind::Slice,
    );
    if let CellValue::Number(rate) = irr_func
        .evaluate(std::slice::from_ref(&salvage_slice), &ctx)
        .unwrap()
    {
        assert!(
            (rate - (-0.999_999)).abs() < 1e-14,
            "Salvage IRR was {rate}"
        );
    } else {
        panic!("Expected Number for salvage IRR");
    }

    // Direct evaluate arity and range-kind guards on IRR
    assert_eq!(
        irr_func.evaluate(&[], &ctx),
        Err(FunctionError::TooFewArguments {
            function: "IRR",
            expected: 1,
            found: 0,
        })
    );
    assert_eq!(
        irr_func.evaluate(&[FunctionArg::Scalar(CellValue::Number(-100.0))], &ctx),
        Err(FunctionError::InvalidArgumentKind {
            function: "IRR",
            expected: "range",
            found: "scalar",
        })
    );
}

#[test]
fn test_scenario_5_xirr_non_periodic_solver() {
    let registry = FunctionRegistry::standard();
    let xirr_func = registry.lookup("XIRR").unwrap();
    let ctx = MockContext;

    // Exactly 1 year apart: [-1000, 1100] gives exactly 10%
    let args = vec![
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(-1000.0), CellValue::Number(1100.0)],
            ReferenceKind::Slice,
        ),
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(45292.0), CellValue::Number(45657.0)],
            ReferenceKind::Slice,
        ),
    ];
    let res = xirr_func.evaluate(&args, &ctx).unwrap();
    if let CellValue::Number(rate) = res {
        assert!((rate - 0.10).abs() < 1e-4, "XIRR was {rate}");
    } else {
        panic!("Expected Number, got {res:?}");
    }

    // OOB serial in XIRR dates returns #NUM!
    assert_eq!(
        xirr_func.evaluate(
            &[
                args[0].clone(),
                FunctionArg::range(
                    2,
                    1,
                    vec![CellValue::Number(0.0), CellValue::Number(45657.0)],
                    ReferenceKind::Slice,
                ),
            ],
            &ctx,
        ),
        Ok(CellValue::Error(ExcelError::Num))
    );

    // Realistic multi-period non-periodic project
    let dates = vec![
        CellValue::Number(45292.0), // 2024-01-01
        CellValue::Number(45352.0), // 2024-03-01
        CellValue::Number(45657.0), // 2024-12-31
        CellValue::Number(46022.0), // 2025-12-31
    ];
    let values = vec![
        CellValue::Number(-10000.0),
        CellValue::Number(-2000.0),
        CellValue::Number(6000.0),
        CellValue::Number(9000.0),
    ];
    let multi_args = vec![
        FunctionArg::range(4, 1, values, ReferenceKind::Slice),
        FunctionArg::range(4, 1, dates, ReferenceKind::Slice),
    ];
    let multi_res = xirr_func.evaluate(&multi_args, &ctx).unwrap();
    if let CellValue::Number(rate) = multi_res {
        assert!(rate > 0.05 && rate < 0.25, "XIRR multi-period was {rate}");
    } else {
        panic!("Expected Number, got {multi_res:?}");
    }

    // Fractional timestamps in XIRR truncate to integer days
    let trunc_dates = vec![
        CellValue::Number(45292.6),
        CellValue::Number(45352.1),
        CellValue::Number(45657.9),
        CellValue::Number(46022.4),
    ];
    let trunc_args = vec![
        FunctionArg::range(
            4,
            1,
            vec![
                CellValue::Number(-10000.0),
                CellValue::Number(-2000.0),
                CellValue::Number(6000.0),
                CellValue::Number(9000.0),
            ],
            ReferenceKind::Slice,
        ),
        FunctionArg::range(4, 1, trunc_dates, ReferenceKind::Slice),
    ];
    let trunc_res = xirr_func.evaluate(&trunc_args, &ctx).unwrap();
    if let CellValue::Number(rate) = trunc_res {
        let CellValue::Number(expected_rate) = multi_res else {
            unreachable!();
        };
        assert!(
            (rate - expected_rate).abs() < 1e-9,
            "Truncated dates should match integer dates"
        );
    } else {
        panic!("Expected Number, got {trunc_res:?}");
    }

    // guess <= -1.0 in XIRR returns #NUM!
    for bad_guess in [-1.0, -1.5, -100.0] {
        let bad_guess_args = vec![
            args[0].clone(),
            args[1].clone(),
            FunctionArg::Scalar(CellValue::Number(bad_guess)),
        ];
        assert_eq!(
            xirr_func.evaluate(&bad_guess_args, &ctx).unwrap(),
            CellValue::Error(ExcelError::Num),
            "expected #NUM! for XIRR guess = {bad_guess}"
        );
    }

    // Runtime ExcelError in `guess` bubbles before sign-alternation `#NUM!`
    let xirr_guess_err_args = vec![
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(100.0), CellValue::Number(200.0)],
            ReferenceKind::Slice,
        ),
        args[1].clone(),
        FunctionArg::Scalar(CellValue::Error(ExcelError::Div0)),
    ];
    assert_eq!(
        xirr_func.evaluate(&xirr_guess_err_args, &ctx).unwrap(),
        CellValue::Error(ExcelError::Div0)
    );

    // Leading-zero XIRR cash flows with extreme guess = 1e160 converge to true root 0.10
    let xirr_lead_zero = vec![
        FunctionArg::range(
            3,
            1,
            vec![
                CellValue::Number(0.0),
                CellValue::Number(-1000.0),
                CellValue::Number(1100.0),
            ],
            ReferenceKind::Slice,
        ),
        FunctionArg::range(
            3,
            1,
            vec![
                CellValue::Number(45292.0),
                CellValue::Number(45657.0),
                CellValue::Number(46022.0),
            ],
            ReferenceKind::Slice,
        ),
        FunctionArg::Scalar(CellValue::Number(1e160)),
    ];
    if let CellValue::Number(rate) = xirr_func.evaluate(&xirr_lead_zero, &ctx).unwrap() {
        assert!((rate - 0.10).abs() < 1e-12, "Leading-zero XIRR was {rate}");
    } else {
        panic!("Expected Number for leading-zero XIRR");
    }

    // Rootless and same-day cancelling XIRR schedules return #NUM!
    let xirr_same_day_cancel = vec![
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(-100.0), CellValue::Number(100.0)],
            ReferenceKind::Slice,
        ),
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(45292.0), CellValue::Number(45292.0)],
            ReferenceKind::Slice,
        ),
    ];
    assert_eq!(
        xirr_func.evaluate(&xirr_same_day_cancel, &ctx).unwrap(),
        CellValue::Error(ExcelError::Num)
    );

    // Severe-loss salvage XIRR and same-day huge-notional cancellation preserve precision
    let xirr_salvage = vec![
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(-1_000_000.0), CellValue::Number(1.0)],
            ReferenceKind::Slice,
        ),
        args[1].clone(),
    ];
    if let CellValue::Number(rate) = xirr_func.evaluate(&xirr_salvage, &ctx).unwrap() {
        assert!(
            (rate - (-0.999_999)).abs() < 1e-14,
            "Salvage XIRR was {rate}"
        );
    } else {
        panic!("Expected Number for salvage XIRR");
    }

    // Half-year (182-day) salvage XIRR converges to within 2e-16 of exact root -0.999_999_999_999_073_1
    let xirr_half_year_salvage = vec![
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(-1_000_000.0), CellValue::Number(1.0)],
            ReferenceKind::Slice,
        ),
        FunctionArg::range(
            2,
            1,
            vec![CellValue::Number(45292.0), CellValue::Number(45474.0)],
            ReferenceKind::Slice,
        ),
    ];
    if let CellValue::Number(rate) = xirr_func.evaluate(&xirr_half_year_salvage, &ctx).unwrap() {
        assert!(
            (rate - (-0.999_999_999_999_073_1)).abs() <= 2e-16,
            "Half-year salvage XIRR was {rate:.16}"
        );
    } else {
        panic!("Expected Number for half-year salvage XIRR");
    }
}

#[test]
fn test_scenario_6_pmt_annuity_payments() {
    let registry = FunctionRegistry::standard();
    let pmt_func = registry.lookup("PMT").unwrap();
    let ctx = MockContext;

    // Loan: $10,000 at 8% annual rate paid monthly for 10 years (120 months)
    // Type 0 (period end): PMT(0.08/12, 120, 10000) = -121.32759
    let rate = 0.08 / 12.0;
    let nper = 120.0;
    let pv = 10000.0;

    let args_end = vec![
        FunctionArg::Scalar(CellValue::Number(rate)),
        FunctionArg::Scalar(CellValue::Number(nper)),
        FunctionArg::Scalar(CellValue::Number(pv)),
    ];
    let res_end = pmt_func.evaluate(&args_end, &ctx).unwrap();
    if let CellValue::Number(pmt) = res_end {
        assert!((pmt - (-121.32759)).abs() < 1e-4, "PMT end was {pmt}");
    } else {
        panic!("Expected Number, got {res_end:?}");
    }

    // Type 1 (period start): PMT(0.08/12, 120, 10000, 0, 1) = -120.52409
    let args_start = vec![
        FunctionArg::Scalar(CellValue::Number(rate)),
        FunctionArg::Scalar(CellValue::Number(nper)),
        FunctionArg::Scalar(CellValue::Number(pv)),
        FunctionArg::Scalar(CellValue::Number(0.0)),
        FunctionArg::Scalar(CellValue::Number(1.0)),
    ];
    let res_start = pmt_func.evaluate(&args_start, &ctx).unwrap();
    if let CellValue::Number(pmt) = res_start {
        assert!((pmt - (-120.52409)).abs() < 1e-4, "PMT start was {pmt}");
    } else {
        panic!("Expected Number, got {res_start:?}");
    }

    // Zero interest rate: PMT(0, 10, 1000) = -100.0
    let args_zero_rate = vec![
        FunctionArg::Scalar(CellValue::Number(0.0)),
        FunctionArg::Scalar(CellValue::Number(10.0)),
        FunctionArg::Scalar(CellValue::Number(1000.0)),
    ];
    let res_zero = pmt_func.evaluate(&args_zero_rate, &ctx).unwrap();
    assert_eq!(res_zero, CellValue::Number(-100.0));

    // nper = 0 and rate <= -1.0 return #NUM!
    for bad_pmt_args in [
        vec![
            FunctionArg::Scalar(CellValue::Number(0.05)),
            FunctionArg::Scalar(CellValue::Number(0.0)),
            FunctionArg::Scalar(CellValue::Number(1000.0)),
        ],
        vec![
            FunctionArg::Scalar(CellValue::Number(0.0)),
            FunctionArg::Scalar(CellValue::Number(0.0)),
            FunctionArg::Scalar(CellValue::Number(1000.0)),
        ],
        vec![
            FunctionArg::Scalar(CellValue::Number(-1.0)),
            FunctionArg::Scalar(CellValue::Number(5.0)),
            FunctionArg::Scalar(CellValue::Number(1000.0)),
        ],
        vec![
            FunctionArg::Scalar(CellValue::Number(-1.5)),
            FunctionArg::Scalar(CellValue::Number(4.0)),
            FunctionArg::Scalar(CellValue::Number(1000.0)),
        ],
        vec![
            FunctionArg::Scalar(CellValue::Number(0.0)),
            FunctionArg::Scalar(CellValue::Number(1.0)),
            FunctionArg::Scalar(CellValue::Number(1e308)),
            FunctionArg::Scalar(CellValue::Number(1e308)),
        ],
    ] {
        assert_eq!(
            pmt_func.evaluate(&bad_pmt_args, &ctx).unwrap(),
            CellValue::Error(ExcelError::Num)
        );
    }

    // Non-integer `type` argument in PMT returns #NUM!
    let args_fractional_type = vec![
        FunctionArg::Scalar(CellValue::Number(0.05)),
        FunctionArg::Scalar(CellValue::Number(10.0)),
        FunctionArg::Scalar(CellValue::Number(-1000.0)),
        FunctionArg::Scalar(CellValue::Number(0.0)),
        FunctionArg::Scalar(CellValue::Number(0.5)),
    ];
    assert_eq!(
        pmt_func.evaluate(&args_fractional_type, &ctx),
        Ok(CellValue::Error(ExcelError::Num))
    );

    // Integer `type` outside {0, 1} returns #NUM!
    for bad_type in [2_i64, -1, 5] {
        assert_eq!(
            pmt_func.evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(0.05)),
                    FunctionArg::Scalar(CellValue::Number(10.0)),
                    FunctionArg::Scalar(CellValue::Number(-1000.0)),
                    FunctionArg::Scalar(CellValue::Number(0.0)),
                    FunctionArg::Scalar(CellValue::Number(bad_type as f64)),
                ],
                &ctx,
            ),
            Ok(CellValue::Error(ExcelError::Num))
        );
    }
}

#[test]
fn test_scenario_7_ipmt_and_ppmt_retired() {
    let registry = FunctionRegistry::standard();

    for (formula, fn_name) in [
        ("IPMT(0.06 / 12, 1, 36, -10000)", "IPMT"),
        ("PPMT(0.06 / 12, 1, 36, -10000)", "PPMT"),
        ("IF(FALSE, IPMT(0.05, 1, 10, -1000), 0)", "IPMT"),
        ("IF(FALSE, PPMT(0.05, 1, 10, -1000), 0)", "PPMT"),
    ] {
        let expr = Expr::parse(formula).unwrap();
        assert_eq!(
            registry.validate_expr(&expr),
            Err(FunctionError::UnknownFunction(fn_name.into())),
            "expected UnknownFunction for {formula}"
        );
    }
}

#[test]
fn test_scenario_8_end_to_end_formula_evaluation() {
    let mut symbols = SymbolTable::new();
    let sheet = SheetId::from("Sheet1");
    let registry = FunctionRegistry::standard();

    let table = TableSpec {
        id: TableId::from("DebtService"),
        title: "DebtService".into(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![ColumnSpec::new("value")],
        rows: vec![
            RowSpec::new("loan_amount"),
            RowSpec::new("interest_rate"),
            RowSpec::new("periods"),
            RowSpec::new("monthly_pmt"),
            RowSpec::new("cf0"),
            RowSpec::new("cf1"),
            RowSpec::new("cf2"),
            RowSpec::new("cf3"),
        ],
        conditional_formats: Vec::new(),
    };
    symbols.register_table(sheet, &table).unwrap();

    let origin = CellId::new("DebtService", "monthly_pmt", "value");
    let mut values = IndexMap::new();
    values.insert(
        CellId::new("DebtService", "loan_amount", "value"),
        CellValue::Number(10000.0),
    );
    values.insert(
        CellId::new("DebtService", "interest_rate", "value"),
        CellValue::Number(0.08 / 12.0),
    );
    values.insert(
        CellId::new("DebtService", "periods", "value"),
        CellValue::Number(120.0),
    );
    values.insert(
        CellId::new("DebtService", "cf0", "value"),
        CellValue::Number(-10000.0),
    );
    values.insert(
        CellId::new("DebtService", "cf1", "value"),
        CellValue::Number(3000.0),
    );
    values.insert(
        CellId::new("DebtService", "cf2", "value"),
        CellValue::Number(4200.0),
    );
    values.insert(
        CellId::new("DebtService", "cf3", "value"),
        CellValue::Number(6800.0),
    );

    // PMT formula
    let pmt_res = eval_str(
        "PMT(DebtService[\"interest_rate\", \"value\"], DebtService[\"periods\", \"value\"], DebtService[\"loan_amount\", \"value\"])",
        &symbols,
        &values,
        &registry,
        &origin,
    );
    if let CellValue::Number(pmt) = pmt_res {
        assert!((pmt - (-121.32759)).abs() < 1e-4);
    } else {
        panic!("Expected Number, got {pmt_res:?}");
    }

    // NPV formula referencing range slice
    let npv_res = eval_str(
        "NPV(0.10, DebtService[\"cf0\"..\"cf3\", \"value\"])",
        &symbols,
        &values,
        &registry,
        &origin,
    );
    if let CellValue::Number(npv) = npv_res {
        assert!((npv - 1188.44341).abs() < 1e-4);
    } else {
        panic!("Expected Number, got {npv_res:?}");
    }

    // IRR formula referencing range slice
    let irr_res = eval_str(
        "IRR(DebtService[\"cf0\"..\"cf3\", \"value\"])",
        &symbols,
        &values,
        &registry,
        &origin,
    );
    if let CellValue::Number(irr) = irr_res {
        assert!((irr - 0.1634).abs() < 1e-3);
    } else {
        panic!("Expected Number, got {irr_res:?}");
    }
}

#[test]
fn test_npv_subnormal_underflow_and_financial_direct_guards_and_error_bubbling() {
    use f8_core::functions::FunctionError;

    let registry = FunctionRegistry::standard();
    let npv_fn = registry.lookup("NPV").unwrap();
    let xnpv_fn = registry.lookup("XNPV").unwrap();
    let xirr_fn = registry.lookup("XIRR").unwrap();
    let ctx = MockContext;

    // 1. NPV with rate = -0.9 over 325 periods: (1 + rate)^325 underflows IEEE-754 f64 to 0.0
    let mut trailing_zeros = vec![CellValue::Number(100.0)];
    trailing_zeros.extend(std::iter::repeat_n(CellValue::Number(0.0), 325));
    let npv_zero_tail = npv_fn
        .evaluate(
            &[
                FunctionArg::Scalar(CellValue::Number(-0.9)),
                FunctionArg::range(326, 1, trailing_zeros, ReferenceKind::Slice),
            ],
            &ctx,
        )
        .unwrap();
    let CellValue::Number(v_zero_tail) = npv_zero_tail else {
        panic!("expected finite NPV for trailing zeros, got {npv_zero_tail:?}");
    };
    assert!((v_zero_tail - 1000.0).abs() < 1e-11);

    let mut overflow_tail = vec![CellValue::Number(0.0); 325];
    overflow_tail[324] = CellValue::Number(1.0);
    let npv_overflow = npv_fn
        .evaluate(
            &[
                FunctionArg::Scalar(CellValue::Number(-0.9)),
                FunctionArg::range(325, 1, overflow_tail, ReferenceKind::Slice),
            ],
            &ctx,
        )
        .unwrap();
    assert_eq!(
        npv_overflow,
        CellValue::Error(ExcelError::Num),
        "true f64 overflow must return #NUM!, not #DIV/0!"
    );

    // 2. Eager ExcelError in dates or guess bubbles before date-serial domain #NUM!
    let cfs_valid = FunctionArg::range(
        2,
        1,
        vec![CellValue::Number(-100.0), CellValue::Number(120.0)],
        ReferenceKind::Slice,
    );
    let dates_bad_then_div0 = FunctionArg::range(
        2,
        1,
        vec![CellValue::Number(0.0), CellValue::Error(ExcelError::Div0)],
        ReferenceKind::Slice,
    );
    assert_eq!(
        xnpv_fn
            .evaluate(
                &[
                    FunctionArg::Scalar(CellValue::Number(0.1)),
                    cfs_valid.clone(),
                    dates_bad_then_div0,
                ],
                &ctx
            )
            .unwrap(),
        CellValue::Error(ExcelError::Div0)
    );

    let dates_bad_first = FunctionArg::range(
        2,
        1,
        vec![CellValue::Number(0.0), CellValue::Number(45657.0)],
        ReferenceKind::Slice,
    );
    assert_eq!(
        xirr_fn
            .evaluate(
                &[
                    cfs_valid.clone(),
                    dates_bad_first,
                    FunctionArg::Scalar(CellValue::Error(ExcelError::Div0)),
                ],
                &ctx
            )
            .unwrap(),
        CellValue::Error(ExcelError::Div0)
    );

    // 3. Direct .evaluate() guards 2D slices and unequal lengths on XNPV and XIRR
    let slice_2d = FunctionArg::range(2, 2, vec![CellValue::Number(1.0); 4], ReferenceKind::Slice);
    assert_eq!(
        xnpv_fn.evaluate(
            &[
                FunctionArg::Scalar(CellValue::Number(0.1)),
                slice_2d.clone(),
                slice_2d.clone(),
            ],
            &ctx
        ),
        Err(FunctionError::ExpectedOneDimensionalSlice {
            function: "XNPV",
            param: "values",
            rows: 2,
            cols: 2,
        })
    );
    let dates_3 = FunctionArg::range(
        3,
        1,
        vec![
            CellValue::Number(45292.0),
            CellValue::Number(45657.0),
            CellValue::Number(46022.0),
        ],
        ReferenceKind::Slice,
    );
    assert_eq!(
        xirr_fn.evaluate(&[cfs_valid, dates_3], &ctx),
        Err(FunctionError::LengthMismatch {
            function: "XIRR",
            expected: 2,
            found: 3,
        })
    );
}

#[test]
fn test_tvm_pmt_numerical_upgrade_and_pv_fv_closed_form() {
    let mut symbols = SymbolTable::new();
    let table = TableSpec {
        id: TableId::from("Tvm"),
        title: "Tvm".into(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![ColumnSpec::new("val")],
        rows: vec![RowSpec::new("origin")],
        conditional_formats: Vec::new(),
    };
    symbols
        .register_table(SheetId::from("Sheet1"), &table)
        .unwrap();
    let registry = FunctionRegistry::standard();
    let values = IndexMap::new();
    let origin = CellId::new("Tvm", "origin", "val");

    let eval_num = |formula: &str| -> f64 {
        let val = eval_str(formula, &symbols, &values, &registry, &origin);
        let CellValue::Number(n) = val else {
            panic!("expected Number for `{formula}`, got {val:?}");
        };
        n
    };
    let eval_err = |formula: &str| -> ExcelError {
        let val = eval_str(formula, &symbols, &values, &registry, &origin);
        let CellValue::Error(e) = val else {
            panic!("expected Error for `{formula}`, got {val:?}");
        };
        e
    };

    // Scenario 3: PMT numerical upgrade
    let pmt_large_pos = eval_num("PMT(0.1, 10000, -1000)");
    assert!((pmt_large_pos - 100.0).abs() <= 1e-12 * 100.0);

    let pmt_large_neg = eval_num("PMT(-0.1, 10000, -1000, 500)");
    assert!((pmt_large_neg - (-50.0)).abs() <= 1e-12 * 50.0);

    let pmt_tiny = eval_num("PMT(1e-12, 360, -10000)");
    let pmt_tiny_expected = 27.777_777_782_791_667;
    assert!((pmt_tiny - pmt_tiny_expected).abs() <= 1e-12 * pmt_tiny_expected);

    // Scenario 4: PV & FV nominal, type=0/1, rate=0, nper=0, negative nper, large nper, tiny rate,
    // zero cash-flow short-circuit, intermediate `_` omission, and domain/overflow errors
    let pv_nom = eval_num("PV(0.08 / 12, 120, -121.32759435535692)");
    assert!((pv_nom - 10_000.0).abs() <= 1e-9);

    let pv_due = eval_num("PV(0.05, 10, -100, _, 1)");
    let pv_due_explicit = eval_num("PV(0.05, 10, -100, 0, 1)");
    assert_eq!(pv_due.to_bits(), pv_due_explicit.to_bits());
    assert!((pv_due - 810.782_167_564_405_9).abs() <= 1e-12 * 810.782_167_564_405_9);

    let pv_zero_rate = eval_num("PV(0, 10, -100, -500)");
    assert_eq!(pv_zero_rate, 1500.0);

    let pv_zero_nper = eval_num("PV(0.05, 0, -100, -500)");
    assert_eq!(pv_zero_nper, 500.0);

    let pv_neg_nper = eval_num("PV(0.05, -2, -100, -1000)");
    let expected_pv_neg_nper =
        -((-1000.0) * 1.05_f64.powi(2) + (-100.0) * (1.0 - 1.05_f64.powi(2)) / 0.05);
    assert!((pv_neg_nper - expected_pv_neg_nper).abs() <= 1e-12 * expected_pv_neg_nper.abs());

    let pv_perp = eval_num("PV(0.1, 10000, -100)");
    assert!((pv_perp - 1000.0).abs() <= 1e-12 * 1000.0);

    let pv_tiny = eval_num("PV(1e-12, 360, -100)");
    assert!((pv_tiny - 35_999.999_993_502).abs() <= 1e-12 * 36_000.0);

    let pv_zero_cf = eval_num("PV(-0.1, 10000, 0, 0)");
    assert_eq!(pv_zero_cf.to_bits(), 0.0_f64.to_bits());

    let fv_nom = eval_num("FV(0.06 / 12, 12, -100, -1000, 0)");
    assert!((fv_nom - 2_295.234_049_154_463_7).abs() <= 1e-12 * 2_295.234_049_154_463_7);

    let fv_due = eval_num("FV(0.05, 10, -100, _, 1)");
    let fv_due_explicit = eval_num("FV(0.05, 10, -100, 0, 1)");
    assert_eq!(fv_due.to_bits(), fv_due_explicit.to_bits());
    assert!((fv_due - 1_320.678_716_232_628_2).abs() <= 1e-12 * 1_320.678_716_232_628_2);

    let fv_zero_rate = eval_num("FV(0, 10, -100, -500)");
    assert_eq!(fv_zero_rate, 1500.0);

    let fv_zero_nper = eval_num("FV(0.05, 0, -100, -500)");
    assert_eq!(fv_zero_nper, 500.0);

    let fv_neg_nper = eval_num("FV(0.05, -2, -100, -1000)");
    let expected_fv_neg_nper =
        -((-1000.0) * 1.05_f64.powi(-2) + (-100.0) * (1.05_f64.powi(-2) - 1.0) / 0.05);
    assert!((fv_neg_nper - expected_fv_neg_nper).abs() <= 1e-12 * expected_fv_neg_nper.abs());

    let fv_large_neg = eval_num("FV(-0.1, 10000, -100)");
    assert!((fv_large_neg - 1000.0).abs() <= 1e-12 * 1000.0);

    let fv_tiny = eval_num("FV(1e-12, 360, -100)");
    assert!((fv_tiny - 36_000.000_006_462).abs() <= 1e-12 * 36_000.0);

    let fv_zero_cf = eval_num("FV(0.1, 10000, 0, 0)");
    assert_eq!(fv_zero_cf.to_bits(), 0.0_f64.to_bits());

    for bad_pv_fv in [
        "PV(-1, 5, -100)",
        "PV(-1.5, 2, -100)",
        "PV(0.05, 10, -100, 0, 2)",
        "PV(0.05, 10, -100, 0, -1)",
        "PV(0.05, 10, -100, 0, 0.5)",
        "PV(-0.1, 10000, 100)",
        "FV(-1, 5, -100)",
        "FV(-1.5, 2, -100)",
        "FV(0.05, 10, -100, 0, 2)",
        "FV(0.05, 10, -100, 0, -1)",
        "FV(0.05, 10, -100, 0, 0.5)",
        "FV(0.1, 10000, 0, -100)",
    ] {
        assert_eq!(
            eval_err(bad_pv_fv),
            ExcelError::Num,
            "expected #NUM! for `{bad_pv_fv}`"
        );
    }
}

#[test]
fn test_tvm_nper_and_rate_accuracy_conditioning_and_domains() {
    let mut symbols = SymbolTable::new();
    let table = TableSpec {
        id: TableId::from("Tvm"),
        title: "Tvm".into(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![ColumnSpec::new("val")],
        rows: vec![RowSpec::new("origin")],
        conditional_formats: Vec::new(),
    };
    symbols
        .register_table(SheetId::from("Sheet1"), &table)
        .unwrap();
    let registry = FunctionRegistry::standard();
    let values = IndexMap::new();
    let origin = CellId::new("Tvm", "origin", "val");

    let eval_num = |formula: &str| -> f64 {
        let val = eval_str(formula, &symbols, &values, &registry, &origin);
        let CellValue::Number(n) = val else {
            panic!("expected Number for `{formula}`, got {val:?}");
        };
        n
    };
    let eval_err = |formula: &str| -> ExcelError {
        let val = eval_str(formula, &symbols, &values, &registry, &origin);
        let CellValue::Error(e) = val else {
            panic!("expected Error for `{formula}`, got {val:?}");
        };
        e
    };

    // Scenario 5: NPER
    let n_loan = eval_num("NPER(0.08 / 12, -121.32759435535692, 10000)");
    assert!((n_loan - 120.0).abs() <= 1e-9);

    let n_due = eval_num("NPER(0.05, -100, 810.7821675644059, _, 1)");
    assert!((n_due - 10.0).abs() <= 1e-9);

    let n_neg = eval_num("NPER(0.1, -100, -500, 100)");
    let expected_neg = (110.0_f64 / 150.0).ln() / 0.1_f64.ln_1p();
    assert!((n_neg - expected_neg).abs() <= 1e-12 * expected_neg.abs());

    let n_unique_zero = eval_num("NPER(0.1, -200, 1000, -1000)");
    assert_eq!(n_unique_zero.to_bits(), 0.0_f64.to_bits());

    let n_zero_rate = eval_num("NPER(0, -100, 1000, 500)");
    assert_eq!(n_zero_rate, 15.0);

    let n_tiny_rate = eval_num("NPER(1e-12, -100, 1000)");
    assert!((n_tiny_rate - 10.000_000_000_055_001).abs() <= 1e-12 * 10.0);

    let n_huge_cf = eval_num("NPER(0.1, -2e307, 1e308)");
    let n_normal_cf = eval_num("NPER(0.1, -200, 1000)");
    assert!((n_huge_cf - n_normal_cf).abs() <= 1e-12 * n_normal_cf);

    // NPER error taxonomy
    assert_eq!(eval_err("NPER(0, 0, 1000)"), ExcelError::Div0);
    assert_eq!(eval_err("NPER(0, 0, 0, 0)"), ExcelError::Div0);
    for bad_nper in [
        "NPER(-1, -100, 1000)",
        "NPER(-1.5, -100, 1000)",
        "NPER(0.1, -100, 1000)",        // perpetuity den == 0
        "NPER(0.1, -100, 1000, -1000)", // indeterminate num == den == 0
        "NPER(0.1, 0, 0, 0)",           // all-zero at rate != 0
        "NPER(0.1, -50, 1000)",         // opposite-sign num/den
        "NPER(0.05, -100, 1000, 0, 2)",
        "NPER(0.05, -100, 1000, 0, 0.5)",
    ] {
        assert_eq!(
            eval_err(bad_nper),
            ExcelError::Num,
            "expected #NUM! for `{bad_nper}`"
        );
    }

    // Scenario 6: RATE fast paths, general solver, multi-root affinity, and domain rejections
    let r_n1_end = eval_num("RATE(1, 0, -1000, 1100)");
    assert!((r_n1_end - 0.10).abs() <= 1e-12);
    let r_n1_near = eval_num("RATE(1, 0, -1000, 1000.001)");
    assert!((r_n1_near - 1e-6).abs() <= 1e-12);
    let r_n1_beg = eval_num("RATE(1, -100, -100, 220, 1)");
    assert!((r_n1_beg - 0.10).abs() <= 1e-12);
    let r_n1_zero = eval_num("RATE(1, -100, 50, 50)");
    assert_eq!(r_n1_zero.to_bits(), 0.0_f64.to_bits());

    let r_lump = eval_num("RATE(10, 0, -1000, 2000)");
    let expected_lump = 2.0_f64.powf(0.1) - 1.0;
    assert!((r_lump - expected_lump).abs() <= 1e-12);
    let r_lump_near = eval_num("RATE(10, 0, -1000, 1000.001)");
    let expected_lump_near = (((1000.001_f64 - 1000.0) / 1000.0).ln_1p() / 10.0).exp_m1();
    assert!((r_lump_near - expected_lump_near).abs() <= 1e-15 * expected_lump_near);
    assert!((r_lump_near - 9.999_995_5e-8).abs() <= 1e-12);
    let r_lump_zero = eval_num("RATE(10, 0, -1000, 1000)");
    assert_eq!(r_lump_zero.to_bits(), 0.0_f64.to_bits());

    // General annuities: type 0 & 1, fractional 0 < nper < 1, negative root, difficult guess,
    // huge nper, multi-root affinity, extreme cash flows, intermediate `_` omission
    let r_ann_end = eval_num("RATE(120, -121.32759435535692, 10000)");
    assert!((r_ann_end - 0.08 / 12.0).abs() <= 1e-12);
    let r_ann_beg = eval_num("RATE(10, -100, 810.7821675644059, _, 1)");
    assert!((r_ann_beg - 0.05).abs() <= 1e-12);

    let r_frac_end = eval_num("RATE(0.5, -211.92304845413267, 100)");
    assert!((r_frac_end - 0.08).abs() <= 1e-9);
    let r_frac_beg = eval_num("RATE(0.5, -196.22504486493764, 100, 0, 1)");
    assert!((r_frac_beg - 0.08).abs() <= 1e-9);

    let r_neg = eval_num("RATE(10, -80, 1000)");
    assert!(r_neg < 0.0 && r_neg > -1.0);
    let pv_check = eval_num(&format!("PV({r_neg}, 10, -80)"));
    assert!((pv_check - 1000.0).abs() <= 1e-9);

    let r_hard_zero = eval_num("RATE(10, -100, 1000, 0, 0, -0.999)");
    assert_eq!(
        r_hard_zero.to_bits(),
        0.0_f64.to_bits(),
        "r_hard_zero was {r_hard_zero:?}"
    );

    let r_10000 = eval_num("RATE(10000, -100, 1000)");
    assert!((r_10000 - 0.10).abs() <= 1e-12);
    let r_1e12 = eval_num("RATE(1e12, -100, 1000)");
    assert!((r_1e12 - 0.10).abs() <= 1e-12);

    let r_multi_low = eval_num("RATE(2, 2300, -1000, -3620, 0, 0.05)");
    assert!((r_multi_low - 0.10).abs() <= 1e-12);
    let r_multi_high = eval_num("RATE(2, 2300, -1000, -3620, 0, 0.25)");
    assert!((r_multi_high - 0.20).abs() <= 1e-12);

    let r_skip_guess = eval_num("RATE(10, -100, 1000, _, _, 0.05)");
    assert!(r_skip_guess.abs() <= 1e-12);

    let r_extreme_huge = eval_num("RATE(10, -1.627453948825115e249, 1e250)");
    assert!((r_extreme_huge - 0.10).abs() <= 1e-12);
    let r_extreme_tiny = eval_num("RATE(10, -1.627453948825115e-251, 1e-250)");
    assert!((r_extreme_tiny - 0.10).abs() <= 1e-12);

    // High-guess Beginning with pv + pmt == 0 and high-rate Beginning (integer and fractional nper)
    let r_beg_high_guess_pos = eval_num("RATE(10, -100, 100, 1000, 1, 1e10)");
    assert!((r_beg_high_guess_pos - 0.021_001_695_148_480_437).abs() <= 1e-12);
    let r_beg_high_guess_neg = eval_num("RATE(10, -100, 100, 50, 1, 1e10)");
    assert!((r_beg_high_guess_neg - (-0.666_655_372_782_285_9)).abs() <= 1e-12);

    let pv_beg_hi = 100.000_000_000_1_f64;
    let expected_beg_hi = 100.0 / (pv_beg_hi - 100.0) - 1.0;
    let r_beg_hi = eval_num("RATE(2, -100, 100.0000000001, 0, 1)");
    assert!((r_beg_hi - expected_beg_hi).abs() <= 1e-12 * expected_beg_hi);

    let pv_beg_frac_hi = 99.999_999_f64;
    let q_beg_frac_hi = -100.0 / (pv_beg_frac_hi - 100.0) - 1.0;
    let expected_beg_frac_hi = q_beg_frac_hi * q_beg_frac_hi - 1.0;
    let r_beg_frac_hi = eval_num("RATE(0.5, -100, 99.999999, 0, 1)");
    assert!((r_beg_frac_hi - expected_beg_frac_hi).abs() <= 1e-12 * expected_beg_frac_hi);

    for bad_rate in [
        "RATE(0, -100, 1000)",
        "RATE(-10, -100, 1000)",
        "RATE(10, -100, 1000, 0, 0, -1)",
        "RATE(10, -100, 1000, 0, 0, -1.5)",
        "RATE(10, -100, 1000, 0, 2)",
        "RATE(10, -100, 1000, 0, 0.5)",
        "RATE(1, -100, 0, 100, 0)",
        "RATE(1, -100, 100, 0, 1)",
        "RATE(10, 0, 0, 0)",
        "RATE(2, 0, -1000, 0)",
        "RATE(10, -100, -1000, -500)",
        "RATE(10, -100, 0, 50, 0)",
        "RATE(2, -100, 100, 0, 1)",
        "RATE(10, -100, 100, 0, 1)",
        "RATE(10, -100, 100, -50, 1)",
        "RATE(0.5, -100, 100, 0, 1)",
        "RATE(2, -100, 100, 0, 1, 1e20)",
        "RATE(1.00001, -100, 0, 100, 0)",
        "RATE(0.99999, -100, 0, 100, 0)",
    ] {
        assert_eq!(
            eval_err(bad_rate),
            ExcelError::Num,
            "expected #NUM! for `{bad_rate}`"
        );
    }
}

#[test]
fn test_tvm_strict_stage_a_stage_b_empty_and_left_to_right_error_bubbling() {
    let registry = FunctionRegistry::standard();

    // Stage A static rejections: Text, Boolean, Range/Slice, trailing `_`, required `_`, arity
    for (formula, expected) in [
        (
            "PV(\"0.05\", 10, -100)",
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "PV",
                param: "rate",
                position: 1,
                expected: ValueType::Number,
                found: ValueType::Text,
            }),
        ),
        (
            "FV(0.05, TRUE, -100)",
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "FV",
                param: "nper",
                position: 2,
                expected: ValueType::Number,
                found: ValueType::Boolean,
            }),
        ),
        (
            "NPER(0.05, -100, \"1000\")",
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "NPER",
                param: "pv",
                position: 3,
                expected: ValueType::Number,
                found: ValueType::Text,
            }),
        ),
        (
            "RATE(10, -100, 1000, 0, FALSE)",
            FunctionError::Type(TypeError::InvalidArgumentType {
                function: "RATE",
                param: "type",
                position: 5,
                expected: ValueType::Number,
                found: ValueType::Boolean,
            }),
        ),
        (
            "PV(0.05, 10, T[\"r1\"..\"r2\", \"val\"])",
            FunctionError::SliceInScalarContext { rows: 0, cols: 0 },
        ),
        (
            "FV(0.05, 10, T[\"r1\"..\"r2\", \"val\"])",
            FunctionError::SliceInScalarContext { rows: 0, cols: 0 },
        ),
        (
            "NPER(0.05, T[\"r1\"..\"r2\", \"val\"], 1000)",
            FunctionError::SliceInScalarContext { rows: 0, cols: 0 },
        ),
        (
            "RATE(10, T[\"r1\"..\"r2\", \"val\"], 1000)",
            FunctionError::SliceInScalarContext { rows: 0, cols: 0 },
        ),
        (
            "PV(0.05, 10, -100, _)",
            FunctionError::CannotOmitTrailingArgument {
                function: "PV",
                param: "fv",
                position: 4,
            },
        ),
        (
            "FV(0.05, 10, -100, _, _)",
            FunctionError::CannotOmitTrailingArgument {
                function: "FV",
                param: "pv",
                position: 4,
            },
        ),
        (
            "NPER(0.05, -100, 1000, _)",
            FunctionError::CannotOmitTrailingArgument {
                function: "NPER",
                param: "fv",
                position: 4,
            },
        ),
        (
            "RATE(10, -100, 1000, _, _, _)",
            FunctionError::CannotOmitTrailingArgument {
                function: "RATE",
                param: "fv",
                position: 4,
            },
        ),
        (
            "RATE(10, -100, 1000, _, 0, _)",
            FunctionError::CannotOmitTrailingArgument {
                function: "RATE",
                param: "guess",
                position: 6,
            },
        ),
        (
            "RATE(_, -100, 1000)",
            FunctionError::CannotOmitRequiredArgument {
                function: "RATE",
                param: "nper",
                position: 1,
            },
        ),
        (
            "PV(0.05, 10)",
            FunctionError::TooFewArguments {
                function: "PV",
                expected: 3,
                found: 2,
            },
        ),
        (
            "RATE(10, -100, 1000, 0, 0, 0.1, 1)",
            FunctionError::TooManyArguments {
                function: "RATE",
                expected: 6,
                found: 7,
            },
        ),
    ] {
        let expr = Expr::parse(formula).unwrap();
        assert_eq!(
            registry.validate_expr(&expr),
            Err(expected),
            "unexpected Stage A validation result for `{formula}`"
        );
    }

    // Stage B Empty rejection and left-to-right ExcelError bubbling ahead of domain #NUM! / #DIV/0!
    let mut symbols = SymbolTable::new();
    let table = TableSpec {
        id: TableId::from("T"),
        title: "T".into(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![ColumnSpec::new("val")],
        rows: vec![RowSpec::new("empty"), RowSpec::new("origin")],
        conditional_formats: Vec::new(),
    };
    symbols
        .register_table(SheetId::from("Sheet1"), &table)
        .unwrap();
    let mut values = IndexMap::new();
    values.insert(CellId::new("T", "empty", "val"), CellValue::Empty);
    let origin = CellId::new("T", "origin", "val");

    for (formula, fn_name, param, position) in [
        ("PMT(T[\"empty\", \"val\"], 10, -1000)", "PMT", "rate", 1),
        ("PV(0.05, T[\"empty\", \"val\"], -100)", "PV", "nper", 2),
        ("FV(0.05, 10, T[\"empty\", \"val\"])", "FV", "pmt", 3),
        (
            "NPER(0.05, -100, 1000, T[\"empty\", \"val\"])",
            "NPER",
            "fv",
            4,
        ),
        (
            "RATE(10, -100, 1000, 0, 0, T[\"empty\", \"val\"])",
            "RATE",
            "guess",
            6,
        ),
    ] {
        let expr = Expr::parse(formula).unwrap();
        let err = eval_expr(&expr, &origin, &values, &symbols, &registry).unwrap_err();
        assert!(
            matches!(
                &err,
                f8_core::compiler::eval::EvalError::Type {
                    source: TypeError::EmptyArgument {
                        function,
                        param: p,
                        position: pos,
                    },
                    ..
                } if *function == fn_name && *p == param && *pos == position
            ),
            "expected EmptyArgument for `{formula}`, got {err:?}"
        );
    }

    // Left-to-right ExcelError bubbling beats domain #NUM! / #DIV/0! across all 5 TVM functions
    for (formula, expected_err) in [
        ("PMT(-1, 0, 1000, 0, 1 / 0)", ExcelError::Div0),
        ("PMT(1 / 0, 0, NA(), 0, 2)", ExcelError::Div0),
        ("PV(-1, 10, -100, 0, NA())", ExcelError::Na),
        ("PV(0.05, NA(), 1 / 0)", ExcelError::Na),
        ("FV(-1.5, 10, -100, 0, 1 / 0)", ExcelError::Div0),
        ("FV(0.05, 10, 1 / 0, NA())", ExcelError::Div0),
        ("NPER(0, 0, 0, 0, NA())", ExcelError::Na),
        ("NPER(-1, 100, 1000, 1 / 0, 2)", ExcelError::Div0),
        ("RATE(0, 0, 0, 0, 2, 1 / 0)", ExcelError::Div0),
        ("RATE(-5, NA(), 1 / 0, 0, 2, -2)", ExcelError::Na),
        ("RATE(10, -100, 1000, _, _, 1 / 0)", ExcelError::Div0),
    ] {
        assert_eq!(
            eval_str(formula, &symbols, &values, &registry, &origin),
            CellValue::Error(expected_err),
            "expected left-to-right error {expected_err} for `{formula}`"
        );
    }
}

#[test]
fn test_tvm_quintet_formula_round_trip_identities() {
    use f8_core::Compiler;
    use f8_core::model::manifest::{ProjectManifest, SheetSpec};
    use f8_core::model::table::CellInput;

    let scenarios = [
        ("mortgage", 0.06 / 12.0, 360.0, 300_000.0, 0.0, 0.0),
        ("bond_ytm", 0.035, 20.0, -950.0, 1000.0, 0.0),
        ("lease_due", 0.05 / 12.0, 60.0, 50_000.0, -15_000.0, 1.0),
        ("neg_rate", -0.02, 12.0, 10_000.0, -2_000.0, 0.0),
        ("zero_rate", 0.0, 12.0, 12_000.0, -3_000.0, 0.0),
    ];

    let mut table = TableSpec::new("TvmRoundTrip", "TVM Quintet Round-Trips");
    for col in [
        "rate",
        "nper",
        "pv",
        "fv",
        "timing",
        "pmt_out",
        "pv_back",
        "fv_back",
        "nper_back",
        "rate_back",
    ] {
        table.columns.push(ColumnSpec::new(col).with_header(col));
    }

    for &(id, rate, nper, pv, fv, timing) in &scenarios {
        let row = RowSpec::new(id)
            .with_cell("rate", rate)
            .with_cell("nper", nper)
            .with_cell("pv", pv)
            .with_cell("fv", fv)
            .with_cell("timing", timing)
            .with_cell(
                "pmt_out",
                CellInput::formula(
                    "PMT(@table[@row, \"rate\"], @table[@row, \"nper\"], @table[@row, \"pv\"], @table[@row, \"fv\"], @table[@row, \"timing\"])",
                ),
            )
            .with_cell(
                "pv_back",
                CellInput::formula(
                    "PV(@table[@row, \"rate\"], @table[@row, \"nper\"], @table[@row, \"pmt_out\"], @table[@row, \"fv\"], @table[@row, \"timing\"])",
                ),
            )
            .with_cell(
                "fv_back",
                CellInput::formula(
                    "FV(@table[@row, \"rate\"], @table[@row, \"nper\"], @table[@row, \"pmt_out\"], @table[@row, \"pv\"], @table[@row, \"timing\"])",
                ),
            )
            .with_cell(
                "nper_back",
                CellInput::formula(
                    "NPER(@table[@row, \"rate\"], @table[@row, \"pmt_out\"], @table[@row, \"pv\"], @table[@row, \"fv\"], @table[@row, \"timing\"])",
                ),
            )
            .with_cell(
                "rate_back",
                CellInput::formula(
                    "RATE(@table[@row, \"nper\"], @table[@row, \"pmt_out\"], @table[@row, \"pv\"], @table[@row, \"fv\"], @table[@row, \"timing\"])",
                ),
            );
        table.rows.push(row);
    }

    let manifest = ProjectManifest {
        model_name: "TvmRoundTripModel".into(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "Main".into(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: true,
            layout: Default::default(),
            print: None,
            bands: SheetSpec::stacked_bands([TableId::from("TvmRoundTrip")]),
        }],
    };

    let compiled = Compiler::compile(&manifest, &[table]).unwrap();
    assert!(compiled.errors().is_empty());

    let tbl = TableId::from("TvmRoundTrip");
    for &(id, rate, nper, pv, fv, _) in &scenarios {
        let row = f8_core::model::id::RowId::from(id);
        let get = |col: &str| -> f64 {
            let val = compiled
                .cell_value(&tbl, &row, &f8_core::model::id::ColId::from(col))
                .unwrap();
            let CellValue::Number(n) = val else {
                panic!("{id}.{col}: expected Number, got {val:?}");
            };
            n
        };
        let pv_back = get("pv_back");
        let fv_back = get("fv_back");
        let nper_back = get("nper_back");
        let rate_back = get("rate_back");

        assert!(
            (pv_back - pv).abs() <= 1e-12 * pv.abs().max(1.0),
            "{id}: pv_back={pv_back}, expected {pv}"
        );
        assert!(
            (fv_back - fv).abs() <= 1e-12 * fv.abs().max(pv.abs()).max(1.0),
            "{id}: fv_back={fv_back}, expected {fv}"
        );
        assert!(
            (nper_back - nper).abs() <= 1e-12 * nper.abs().max(1.0),
            "{id}: nper_back={nper_back}, expected {nper}"
        );
        assert!(
            (rate_back - rate).abs() <= 1e-12 * rate.abs().max(1.0),
            "{id}: rate_back={rate_back}, expected {rate}"
        );
    }
}
