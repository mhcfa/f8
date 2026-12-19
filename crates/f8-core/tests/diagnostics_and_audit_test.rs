#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::collections::BTreeMap;
use std::sync::Arc;

use f8_core::compiler::Compiler;
use f8_core::compiler::compiled::{
    ActionSyntax, CheckOptions, CheckStatus, DependencyTraceFormat, DependencyTraceOptions,
    DependencyTruncation, DiagnosticCode, DiagnosticFilter, DiagnosticSeverity, InspectionError,
    ModelMarkdownDetail, ModelMarkdownOptions, NextAction, RuntimeErrorOrigin,
};
use f8_core::compiler::emission::{EmissionError, EmissionOptions};
use f8_core::compiler::error::{CompilerError, ErrorDiagnostic};
use f8_core::compiler::ir::CellId;
use f8_core::functions::{
    EvalContext, ExcelFunction, FunctionArg, FunctionCategory, FunctionError, FunctionRegistry,
    ParamKind, ParamType, ParameterDef,
};
use f8_core::model::table::{
    CellInput, ColumnSpec, DetailedCellInput, RowSpec, SectionHeaderRowSpec, TableSpec,
    ValueLiteral,
};
use f8_core::model::{
    BandSpec, FormatPreset, LaneSpec, PageOrientation, PaperSize, PrintFitMode, ProjectManifest,
    SheetId, SheetLayoutSpec, SheetPrintSpec, SheetSpec, TableId, ThemeSpec,
};
use f8_core::value::{CellValue, ExcelError, ValueType};
use indexmap::IndexMap;

fn simple_manifest(name: &str, sheet_name: &str, tables: &[&str]) -> ProjectManifest {
    ProjectManifest {
        model_name: name.to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![SheetSpec {
            name: sheet_name.to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: true,
            layout: SheetLayoutSpec::Auto,
            print: None,
            bands: SheetSpec::stacked_bands(tables.iter().map(|t| TableId::from(*t))),
        }],
    }
}

#[test]
fn test_scenario_1_ast_error_origin_tracing_and_ordering() {
    #[derive(Debug)]
    struct CustomEcho;
    static CUSTOM_ECHO_PARAMS: [ParameterDef; 1] = [ParameterDef::required(
        "value",
        "Scalar value",
        ParamKind::Scalar,
        ParamType::Number,
    )];
    impl ExcelFunction for CustomEcho {
        fn name(&self) -> &'static str {
            "MY_ECHO"
        }

        fn category(&self) -> FunctionCategory {
            FunctionCategory::Math
        }

        fn parameters(&self) -> &'static [ParameterDef] {
            &CUSTOM_ECHO_PARAMS
        }

        fn return_type(&self) -> Option<ValueType> {
            Some(ValueType::Number)
        }

        fn evaluate(
            &self,
            args: &[FunctionArg<'_>],
            ctx: &dyn EvalContext,
        ) -> Result<CellValue, FunctionError> {
            let val = args[0].eval_scalar(self.name(), "value", 1, ctx)?;
            match val {
                CellValue::Error(err) => Ok(CellValue::Error(err)),
                CellValue::Number(n) if n < 0.0 => Ok(CellValue::Error(ExcelError::Num)),
                CellValue::Number(n) => Ok(CellValue::Number(n)),
                CellValue::Text(s) => Ok(CellValue::Text(s)),
                CellValue::Boolean(b) => Ok(CellValue::Boolean(b)),
                CellValue::Empty => Ok(CellValue::Empty),
            }
        }
    }

    let mut tbl = TableSpec::new("T", "AST Origin Counterexamples");
    tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    tbl.rows = vec![
        RowSpec::new("err_div0").with_cell("c1", CellInput::formula("1 / 0")),
        RowSpec::new("guarded_na").with_cell("c1", CellInput::formula("NA()")),
        RowSpec::new("ret").with_cell("c1", 42.0),
        RowSpec::new("clean_key").with_cell("c1", "ok"),
        RowSpec::new("case_a_dead_if").with_cell(
            "c1",
            CellInput::formula(r#"IF(TRUE, LN(-1), T["err_div0", @col])"#),
        ),
        RowSpec::new("case_b_iferror_trapped").with_cell(
            "c1",
            CellInput::formula(r#"IFERROR(T["err_div0", @col], 1) / 0"#),
        ),
        RowSpec::new("case_c_count_skip").with_cell(
            "c1",
            CellInput::formula(r#"COUNT(T["err_div0".."err_div0", @col]) + LN(-1)"#),
        ),
        RowSpec::new("case_d_left_to_right").with_cell(
            "c1",
            CellInput::formula(r#"(1 / 0) + T["guarded_na", @col]"#),
        ),
        RowSpec::new("case_e_linear_xlookup").with_cell(
            "c1",
            CellInput::formula(
                r#"XLOOKUP(999, T["err_div0".."err_div0", @col], T["ret".."ret", @col])"#,
            ),
        ),
        RowSpec::new("case_f_propagated")
            .with_cell("c1", CellInput::formula(r#"T["err_div0", @col] + 5"#)),
        RowSpec::new("case_g_binary_xlookup").with_cell(
            "c1",
            CellInput::formula(
                r#"XLOOKUP(999, T["err_div0".."err_div0", @col], T["ret".."ret", @col], 0, 0, 2)"#,
            ),
        ),
        RowSpec::new("case_h_index_select_clean").with_cell(
            "c1",
            CellInput::formula(r#"INDEX(T["err_div0".."ret", @col], 3) + LN(-1)"#),
        ),
        RowSpec::new("case_i_index_select_err").with_cell(
            "c1",
            CellInput::formula(r#"INDEX(T["err_div0".."ret", @col], 1)"#),
        ),
        RowSpec::new("case_j_choose_dead").with_cell(
            "c1",
            CellInput::formula(r#"CHOOSE(1, LN(-1), T["err_div0", @col])"#),
        ),
        RowSpec::new("case_k_iserror_guard").with_cell(
            "c1",
            CellInput::formula(r#"IF(ISERROR(T["err_div0", @col]), LN(-1), 0)"#),
        ),
        RowSpec::new("case_l_na_plus_one").with_cell("c1", CellInput::formula("NA() + 1")),
        RowSpec::new("case_m_custom_prop")
            .with_cell("c1", CellInput::formula(r#"MY_ECHO(T["err_div0", @col])"#)),
        RowSpec::new("case_n_custom_local").with_cell("c1", CellInput::formula("MY_ECHO(-5)")),
        RowSpec::new("case_o_linear_xmatch").with_cell(
            "c1",
            CellInput::formula(r#"XMATCH(999, T["err_div0".."err_div0", @col])"#),
        ),
        RowSpec::new("case_p_binary_xmatch").with_cell(
            "c1",
            CellInput::formula(r#"XMATCH(999, T["err_div0".."err_div0", @col], 0, 2)"#),
        ),
    ];

    let mut registry = FunctionRegistry::standard();
    registry.register(Arc::new(CustomEcho));

    let manifest = simple_manifest("OriginModel", "Main", &["T"]);
    let compiled = Compiler::compile_with_registry(&manifest, &[tbl], &registry).unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::RuntimeError]),
            ..Default::default()
        })
        .unwrap();

    let diag_by_row: BTreeMap<String, _> = diags
        .iter()
        .map(|d| (d.coordinate.as_ref().unwrap().row.as_str().to_string(), d))
        .collect();

    let err_div0 = CellId::new("T", "err_div0", "c1");

    // (a)–(e) are all roots with empty root_causes
    for (row, expected_err) in [
        ("err_div0", ExcelError::Div0),
        ("case_a_dead_if", ExcelError::Num),
        ("case_b_iferror_trapped", ExcelError::Div0),
        ("case_c_count_skip", ExcelError::Num),
        ("case_d_left_to_right", ExcelError::Div0),
        ("case_e_linear_xlookup", ExcelError::Na),
        ("case_h_index_select_clean", ExcelError::Num),
        ("case_j_choose_dead", ExcelError::Num),
        ("case_k_iserror_guard", ExcelError::Num),
        ("case_l_na_plus_one", ExcelError::Na),
        ("case_n_custom_local", ExcelError::Num),
        ("case_o_linear_xmatch", ExcelError::Na),
    ] {
        let d = diag_by_row[row];
        assert_eq!(d.severity, DiagnosticSeverity::Error, "row {row}");
        assert_eq!(d.origin, Some(RuntimeErrorOrigin::Root), "row {row}");
        assert_eq!(d.excel_error, Some(expected_err), "row {row}");
        assert!(
            d.root_causes.is_empty(),
            "row {row} should have no root_causes"
        );
        assert_eq!(d.is_explicit_na, Some(false), "row {row}");
    }

    // guarded_na is unpropagated (case_d short-circuited on 1/0 before reading guarded_na)
    let guarded = diag_by_row["guarded_na"];
    assert_eq!(guarded.severity, DiagnosticSeverity::Warning);
    assert_eq!(guarded.origin, Some(RuntimeErrorOrigin::Root));
    assert_eq!(guarded.is_explicit_na, Some(true));

    // (f), binary xlookup (g), index selecting err (i), custom func prop (m), and binary xmatch (p) propagate err_div0
    for row in [
        "case_f_propagated",
        "case_g_binary_xlookup",
        "case_i_index_select_err",
        "case_m_custom_prop",
        "case_p_binary_xmatch",
    ] {
        let d = diag_by_row[row];
        assert_eq!(d.severity, DiagnosticSeverity::Error, "row {row}");
        assert_eq!(d.origin, Some(RuntimeErrorOrigin::Propagated), "row {row}");
        assert_eq!(d.excel_error, Some(ExcelError::Div0), "row {row}");
        assert_eq!(d.root_causes, vec![err_div0.clone()], "row {row}");
    }

    // Ordering in diagnostics(): Error-severity roots -> Error-severity propagated -> Warning-severity unpropagated NA()
    let first_prop_idx = diags
        .iter()
        .position(|d| d.origin == Some(RuntimeErrorOrigin::Propagated))
        .unwrap();
    let warn_idx = diags
        .iter()
        .position(|d| d.severity == DiagnosticSeverity::Warning)
        .unwrap();
    for d in &diags[..first_prop_idx] {
        assert_eq!(d.severity, DiagnosticSeverity::Error);
        assert_eq!(d.origin, Some(RuntimeErrorOrigin::Root));
    }
    for d in &diags[first_prop_idx..warn_idx] {
        assert_eq!(d.severity, DiagnosticSeverity::Error);
        assert_eq!(d.origin, Some(RuntimeErrorOrigin::Propagated));
    }
    assert_eq!(
        diags[warn_idx].coordinate.as_ref().unwrap().row.as_str(),
        "guarded_na"
    );
    assert_eq!(warn_idx, diags.len() - 1);

    // Ordering in errors(): all roots (error roots then warning roots) before all propagated cascades
    let errors = compiled.errors();
    let err_first_prop = errors
        .iter()
        .position(|e| e.origin == RuntimeErrorOrigin::Propagated)
        .unwrap();
    assert!(
        errors[..err_first_prop]
            .iter()
            .all(|e| e.origin == RuntimeErrorOrigin::Root)
    );
    assert!(
        errors[err_first_prop..]
            .iter()
            .all(|e| e.origin == RuntimeErrorOrigin::Propagated)
    );
    // Unpropagated NA() warning root comes right after error roots and before propagated errors
    assert_eq!(
        errors[err_first_prop - 1].coordinate.row.as_str(),
        "guarded_na"
    );
}

#[test]
fn test_scenario_2_explicit_na_severity_and_escalation_invariant() {
    let build_model = |with_downstream_avg: bool| {
        let mut tbl = TableSpec::new("Val", "Valuation");
        tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
        tbl.rows = vec![
            RowSpec::new("ev").with_cell("c1", 100.0),
            RowSpec::new("ebitda").with_cell("c1", -5.0),
            RowSpec::new("ev_ebitda").with_cell(
                "c1",
                CellInput::formula(
                    r#"IF(Val["ebitda", @col] > 0, Val["ev", @col] / Val["ebitda", @col], NA())"#,
                ),
            ),
            RowSpec::new("trapped").with_cell(
                "c1",
                CellInput::formula(r#"IFERROR(Val["ev_ebitda", @col], 0)"#),
            ),
        ];
        if with_downstream_avg {
            tbl.rows.push(RowSpec::new("avg_mult").with_cell(
                "c1",
                CellInput::formula(r#"AVERAGE(Val["ev_ebitda".."ev_ebitda", @col])"#),
            ));
        }
        let manifest = simple_manifest("NaModel", "Main", &["Val"]);
        Compiler::compile(&manifest, &[tbl]).unwrap()
    };

    // Model 1: unpropagated explicit NA() (trapped by IFERROR)
    let m1 = build_model(false);
    let r1 = m1.check(&CheckOptions::default()).unwrap();
    assert_eq!(r1.status, CheckStatus::Warnings);
    assert_eq!(r1.error_count, 0);
    assert_eq!(r1.root_error_count, 0);
    assert_eq!(r1.warning_count, 1);
    assert!(!m1.has_errors());
    let d1 = m1.diagnostics(&DiagnosticFilter::default()).unwrap();
    assert_eq!(d1.len(), 1);
    assert_eq!(d1[0].code, DiagnosticCode::RuntimeError);
    assert_eq!(d1[0].severity, DiagnosticSeverity::Warning);
    assert_eq!(d1[0].origin, Some(RuntimeErrorOrigin::Root));
    assert_eq!(d1[0].is_explicit_na, Some(true));
    assert_eq!(d1[0].excel_error, Some(ExcelError::Na));
    // Strict emission succeeds for warnings-only explicit NA()
    let bytes = m1
        .emit_workbook(&EmissionOptions::default().with_strict(true))
        .unwrap();
    assert!(!bytes.is_empty());

    // Model 2: downstream AVERAGE propagates the NA() -> root escalates to Error
    let m2 = build_model(true);
    let r2 = m2.check(&CheckOptions::default()).unwrap();
    assert_eq!(r2.status, CheckStatus::Errors);
    assert_eq!(r2.error_count, 2);
    assert_eq!(r2.root_error_count, 1);
    assert_eq!(r2.warning_count, 0);
    assert!(m2.has_errors());
    let roots = m2
        .diagnostics(&DiagnosticFilter {
            severity: Some(DiagnosticSeverity::Error),
            roots_only: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(
        roots[0].coordinate,
        Some(CellId::new("Val", "ev_ebitda", "c1"))
    );
    assert_eq!(roots[0].severity, DiagnosticSeverity::Error);
    assert_eq!(roots[0].is_explicit_na, Some(true));

    // XLOOKUP not-found #N/A is always Error with is_explicit_na == false
    let mut xtbl = TableSpec::new("Lk", "Lookup");
    xtbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    xtbl.rows = vec![
        RowSpec::new("k").with_cell("c1", "a"),
        RowSpec::new("v").with_cell("c1", 1.0),
        RowSpec::new("miss").with_cell(
            "c1",
            CellInput::formula(r#"XLOOKUP("z", Lk["k".."k", @col], Lk["v".."v", @col])"#),
        ),
    ];
    let xm = Compiler::compile(&simple_manifest("Lk", "Main", &["Lk"]), &[xtbl]).unwrap();
    let xd = xm.diagnostics(&DiagnosticFilter::default()).unwrap();
    assert_eq!(xd.len(), 1);
    assert_eq!(xd[0].severity, DiagnosticSeverity::Error);
    assert_eq!(xd[0].is_explicit_na, Some(false));
    assert!(xm.has_errors());
}

#[test]
fn test_scenario_3_bounded_check_triage_and_language_adapted_markdown() {
    // 10 root errors + 30 propagated cascades + a wide sheet triggering PRINT_LOW_SCALE
    let mut err_tbl = TableSpec::new("Errs", "Error Cascade");
    err_tbl.columns = vec![
        ColumnSpec::new("r").with_header("Root"),
        ColumnSpec::new("p1").with_header("P1"),
        ColumnSpec::new("p2").with_header("P2"),
        ColumnSpec::new("p3").with_header("P3"),
    ];
    for i in 1..=10 {
        err_tbl.rows.push(
            RowSpec::new(format!("row_{i:02}"))
                .with_cell("r", CellInput::formula("1 / 0"))
                .with_cell("p1", CellInput::formula(r#"Errs[@row, "r"] + 1"#))
                .with_cell("p2", CellInput::formula(r#"Errs[@row, "p1"] + 1"#))
                .with_cell("p3", CellInput::formula(r#"Errs[@row, "p2"] + 1"#)),
        );
    }

    let mut wide_tbl = TableSpec::new("Wide", "Very Wide Print Sheet");
    for c in 1..=20 {
        wide_tbl
            .columns
            .push(ColumnSpec::new(format!("c{c}")).with_header(format!("Col{c}")));
    }
    let mut wide_row = RowSpec::new("r1");
    for c in 1..=20 {
        wide_row = wide_row.with_cell(format!("c{c}"), CellInput::number(c as f64));
    }
    wide_tbl.rows.push(wide_row);

    let manifest = ProjectManifest {
        model_name: "TriageModel".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![
            SheetSpec {
                name: "Errors".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("Errs")]),
            },
            SheetSpec {
                name: "WidePrint".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: Some(SheetPrintSpec {
                    paper_size: PaperSize::Letter,
                    orientation: PageOrientation::Portrait,
                    fit: PrintFitMode::FitWidth,
                    center_horizontally: true,
                    header: None,
                    footer: None,
                }),
                bands: SheetSpec::stacked_bands([TableId::from("Wide")]),
            },
        ],
    };

    let compiled = Compiler::compile(&manifest, &[err_tbl, wide_tbl]).unwrap();
    let report = compiled.check(&CheckOptions::default()).unwrap();

    assert_eq!(report.status, CheckStatus::Errors);
    assert_eq!(report.error_count, 40);
    assert_eq!(report.root_error_count, 10);
    assert!(report.warning_count >= 1);

    let rt_item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::RuntimeError && i.severity == DiagnosticSeverity::Error)
        .unwrap();
    assert_eq!(rt_item.count, 40);
    assert_eq!(rt_item.root_count, Some(10));
    assert_eq!(rt_item.affected_targets.len(), 5);
    assert_eq!(rt_item.truncated_count, 5);
    assert_eq!(
        rt_item.next_action,
        NextAction::Diagnostics {
            codes: vec![DiagnosticCode::RuntimeError],
            severity: Some(DiagnosticSeverity::Error),
            roots_only: true,
            sheets: Vec::new(),
            tables: Vec::new(),
        }
    );

    let print_item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::PrintLowScale)
        .unwrap();
    assert_eq!(
        print_item.next_action,
        NextAction::Layout {
            sheets: vec![SheetId::from("WidePrint")],
        }
    );

    let md_rust = report.to_markdown(ActionSyntax::Rust);
    let md_py = report.to_markdown(ActionSyntax::Python);
    let md_ts = report.to_markdown(ActionSyntax::TypeScript);

    assert!(md_rust.contains("DiagnosticFilter { codes: Some(vec![DiagnosticCode::RuntimeError])"));
    assert!(md_rust.contains("ModelMarkdownDetail::Layout"));

    assert!(md_py.contains(
        r#"model.diagnostics(codes=["RUNTIME_ERROR"], severity="error", roots_only=True)"#
    ));
    assert!(md_py.contains(r#"model.to_markdown("layout", sheets=["WidePrint"])"#));

    assert!(md_ts.contains(
        r#"model.diagnostics({ codes: ["RUNTIME_ERROR"], severity: "error", rootsOnly: true })"#
    ));
    assert!(md_ts.contains(r#"model.toMarkdown("layout", { sheets: ["WidePrint"] })"#));
    assert!(md_py.contains("(+5 more)"));
}

#[test]
fn test_scenario_4_recomputed_model_symmetry_and_fast_path_has_errors() {
    let mut tbl = TableSpec::new("Calc", "Calc");
    for c in 1..=20 {
        tbl.columns
            .push(ColumnSpec::new(format!("c{c}")).with_header(format!("C{c}")));
    }
    let mut r_num = RowSpec::new("num");
    let mut r_den = RowSpec::new("den");
    let r_rat = RowSpec::new("rat").with_expr(r#"Calc["num", @col] / Calc["den", @col]"#);
    let r_dbl = RowSpec::new("dbl").with_expr(r#"Calc["rat", @col] * 2"#);
    for c in 1..=20 {
        r_num = r_num.with_cell(format!("c{c}"), CellInput::number(100.0));
        r_den = r_den.with_cell(format!("c{c}"), CellInput::number(4.0));
    }
    tbl.rows = vec![r_num, r_den, r_rat, r_dbl];

    let manifest = ProjectManifest {
        model_name: "RecompModel".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![SheetSpec {
            name: "Main".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: true,
            layout: SheetLayoutSpec::Auto,
            print: Some(SheetPrintSpec {
                paper_size: PaperSize::Letter,
                orientation: PageOrientation::Portrait,
                fit: PrintFitMode::FitWidth,
                center_horizontally: true,
                header: None,
                footer: None,
            }),
            bands: SheetSpec::stacked_bands([TableId::from("Calc")]),
        }],
    };

    let compiled = Arc::new(Compiler::compile(&manifest, &[tbl]).unwrap());
    let base_report = compiled.check(&CheckOptions::default()).unwrap();
    assert_eq!(base_report.status, CheckStatus::Warnings);
    assert_eq!(base_report.error_count, 0);
    assert!(base_report.warning_count >= 1);
    assert!(!compiled.has_errors());

    // Empty recompute produces identical CheckReport
    let noop = compiled.recompute(&IndexMap::new()).unwrap();
    assert_eq!(noop.check(&CheckOptions::default()).unwrap(), base_report);
    assert!(!noop.has_errors());

    // Pinning den=0 introduces root + propagated #DIV/0! without mutating base compiled model
    let mut overrides = IndexMap::new();
    overrides.insert(CellId::new("Calc", "den", "c1"), ValueLiteral::Number(0.0));
    let div0 = compiled.recompute(&overrides).unwrap();
    assert!(div0.has_errors());
    let div0_report = div0.check(&CheckOptions::default()).unwrap();
    assert_eq!(div0_report.status, CheckStatus::Errors);
    assert_eq!(div0_report.error_count, 2);
    assert_eq!(div0_report.root_error_count, 1);
    assert_eq!(div0_report.warning_count, base_report.warning_count);

    let rt_diags = div0
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::RuntimeError]),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(rt_diags.len(), 2);
    assert_eq!(rt_diags[0].origin, Some(RuntimeErrorOrigin::Root));
    assert_eq!(
        rt_diags[0].coordinate,
        Some(CellId::new("Calc", "rat", "c1"))
    );
    assert_eq!(rt_diags[1].origin, Some(RuntimeErrorOrigin::Propagated));
    assert_eq!(
        rt_diags[1].coordinate,
        Some(CellId::new("Calc", "dbl", "c1"))
    );
    assert_eq!(
        rt_diags[1].root_causes,
        vec![CellId::new("Calc", "rat", "c1")]
    );

    // Base compiled remains untouched
    assert!(!compiled.has_errors());
    assert_eq!(
        compiled.check(&CheckOptions::default()).unwrap(),
        base_report
    );
}

#[test]
fn test_scenario_5_emission_default_vs_strict() {
    let mut tbl = TableSpec::new("T", "Err");
    tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    tbl.rows = vec![
        RowSpec::new("r1").with_cell("c1", CellInput::formula("1 / 0")),
        RowSpec::new("r2").with_cell("c1", CellInput::formula(r#"T["r1", @col] + 1"#)),
    ];
    let compiled =
        Compiler::compile(&simple_manifest("StrictModel", "Main", &["T"]), &[tbl]).unwrap();

    // Default emission succeeds
    let bytes = compiled.emit_workbook(&EmissionOptions::default()).unwrap();
    assert!(!bytes.is_empty());

    // Strict emission fails with StrictCheckFailed
    let err = compiled
        .emit_workbook(&EmissionOptions::default().with_strict(true))
        .unwrap_err();
    let CompilerError::Emission(EmissionError::StrictCheckFailed {
        error_count,
        root_error_count,
        sample_roots,
    }) = &err
    else {
        panic!("expected StrictCheckFailed, got {err:?}");
    };
    assert_eq!(*error_count, 2);
    assert_eq!(*root_error_count, 1);
    assert_eq!(sample_roots, &vec![CellId::new("T", "r1", "c1")]);

    let diag = err.diagnostic();
    let ErrorDiagnostic::EmissionError { message } = diag else {
        panic!("expected EmissionError diagnostic, got {diag:?}");
    };
    assert!(message.contains("2 runtime error(s)"));
    assert!(message.contains("1 root(s)"));
    assert!(message.contains(r#"T["r1", "c1"]"#));
}

#[test]
fn test_scenario_6_calibrated_layout_and_print_diagnostics() {
    let make_rows_table = |id: &str, num_cols: usize, num_rows: usize| {
        let mut t = TableSpec::new(id, id);
        for c in 1..=num_cols {
            t.columns
                .push(ColumnSpec::new(format!("c{c}")).with_header(format!("C{c}")));
        }
        for r in 1..=num_rows {
            let mut row = RowSpec::new(format!("r{r}"));
            for c in 1..=num_cols {
                row = row.with_cell(format!("c{c}"), CellInput::number((r + c) as f64));
            }
            t.rows.push(row);
        }
        t
    };

    // (a) Low scale print sheet (<60%): 20 cols on portrait Letter fit_width
    let t_low = make_rows_table("LowScaleTbl", 20, 2);

    // (b1) Multi-band fit_width overflow (>0.95pg): two 20-row tables stacked -> 45+ rows > 1pg
    let t_mb1 = make_rows_table("MB1", 3, 20);
    let t_mb2 = make_rows_table("MB2", 3, 20);

    // (b2) Single indivisible 50-row table (~1.5pg) followed by a later band with page_break_before=true:
    // Page group 1 has 1 band, 1 table, est_pages > 1.25 -> must NOT emit PRINT_PAGE_OVERFLOW, while inline `!` remains!
    let t_indiv = make_rows_table("Indiv50", 3, 50);
    let t_after_break = make_rows_table("AfterBreak", 3, 2);

    // (b3) Single 38-row orphan tail (~1.12pg): 0.95 < est_pages <= 1.25 -> MUST emit PRINT_PAGE_OVERFLOW
    let t_orphan = make_rows_table("Orphan38", 3, 38);

    // (c) Subtitles:
    // - SubClip: non-last-lane (2 cols = w:24) with 30-char subtitle clipping against right lane
    // - SubRightLane: right lane in same band, narrow (1 col = w:12), subtitle 10 chars fits
    // - SubCleanSpill: single-lane narrow table (1 col = w:12) on a sheet whose max_end_col is wide (from Band 1),
    //   subtitle 20 chars > table_w (12) but <= sheet runway (38) -> inline sub:1(20ch>w), NO SUBTITLE_OVERFLOW
    // - SubEdgeOver: single-lane table whose subtitle (60 chars) exceeds sheet right edge -> SUBTITLE_OVERFLOW
    let mut sub_clip = make_rows_table("SubClip", 2, 1).with_subtitle("A".repeat(30));
    sub_clip.title = "SubClip".to_string();
    let sub_right = make_rows_table("SubRight", 1, 1);
    let sub_clean = make_rows_table("SubCleanSpill", 1, 1).with_subtitle("B".repeat(20));
    let sub_edge = make_rows_table("SubEdgeOver", 2, 1).with_subtitle("C".repeat(60));

    // (d) Group banner clip on both grid and auto sheets
    let mut hdr_auto = TableSpec::new("HdrAuto", "Header Auto");
    hdr_auto.columns = vec![
        ColumnSpec::new("c1")
            .with_group("Very Long Group Banner Label")
            .with_header("C1"),
    ];
    hdr_auto.rows = vec![RowSpec::new("r1").with_cell("c1", 1.0)];

    let mut hdr_grid = TableSpec::new("HdrGrid", "Header Grid");
    hdr_grid.columns = vec![
        ColumnSpec::new("c1")
            .with_group("Very Long Group Banner Label")
            .with_header("C1"),
    ];
    hdr_grid.rows = vec![RowSpec::new("r1").with_cell("c1", 1.0)];

    // (e) Grid measure text inflation:
    // base_w=12; numeric currency cell "$123,456,789.0" -> 14 + 1 = 15 (sets non_text_floor_w=15);
    // short measure text "13 chars text" (13+1=14 <= 15) must NOT trigger;
    // long measure text "Twenty Five Char Text Val" (25+1=26 > 15) MUST trigger!
    let mut grid_inf = TableSpec::new("GridInf", "Grid Inflation");
    grid_inf.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::new("m1")
            .with_header("M1")
            .with_format(Some(FormatPreset::Currency))
            .with_decimals(Some(1)),
    ];
    grid_inf.rows = vec![
        RowSpec::new("r_num")
            .with_cell("item", "Big Num")
            .with_cell("m1", 123_456_789.0),
        RowSpec::new("r_short_txt")
            .with_cell("item", "Short Txt")
            .with_cell("m1", "13 chars text"),
        RowSpec::new("r_long_txt")
            .with_cell("item", "Long Txt")
            .with_cell("m1", "Twenty Five Char Text Val"),
    ];

    let fit_width_print = |orientation: PageOrientation| {
        Some(SheetPrintSpec {
            paper_size: PaperSize::Letter,
            orientation,
            fit: PrintFitMode::FitWidth,
            center_horizontally: true,
            header: None,
            footer: None,
        })
    };

    let manifest = ProjectManifest {
        model_name: "LayoutCalib".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![
            SheetSpec {
                name: "S_LowScale".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: fit_width_print(PageOrientation::Portrait),
                bands: SheetSpec::stacked_bands([TableId::from("LowScaleTbl")]),
            },
            SheetSpec {
                name: "S_MultiBand".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: fit_width_print(PageOrientation::Portrait),
                bands: SheetSpec::stacked_bands([TableId::from("MB1"), TableId::from("MB2")]),
            },
            SheetSpec {
                name: "S_Indiv50".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: fit_width_print(PageOrientation::Landscape),
                bands: vec![
                    BandSpec::single("Indiv50"),
                    BandSpec::single("AfterBreak").with_page_break_before(true),
                ],
            },
            SheetSpec {
                name: "S_Orphan38".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: fit_width_print(PageOrientation::Landscape),
                bands: SheetSpec::stacked_bands([TableId::from("Orphan38")]),
            },
            SheetSpec {
                name: "S_Subtitles".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: vec![
                    BandSpec::new([LaneSpec::new(["SubClip"]), LaneSpec::new(["SubRight"])]),
                    BandSpec::single("SubCleanSpill"),
                    BandSpec::single("SubEdgeOver"),
                ],
            },
            SheetSpec {
                name: "S_HdrAuto".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("HdrAuto")]),
            },
            SheetSpec {
                name: "S_HdrGrid".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::grid_with_col_width(12.0),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("HdrGrid")]),
            },
            SheetSpec {
                name: "S_GridInf".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::grid_with_col_width(12.0),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("GridInf")]),
            },
        ],
    };

    let compiled = Compiler::compile(
        &manifest,
        &[
            t_low,
            t_mb1,
            t_mb2,
            t_indiv,
            t_after_break,
            t_orphan,
            sub_clip,
            sub_right,
            sub_clean,
            sub_edge,
            hdr_auto,
            hdr_grid,
            grid_inf,
        ],
    )
    .unwrap();

    let by_code = |code: DiagnosticCode| {
        compiled
            .diagnostics(&DiagnosticFilter {
                codes: Some(vec![code]),
                ..Default::default()
            })
            .unwrap()
    };

    // (a) PRINT_LOW_SCALE
    let low_scale = by_code(DiagnosticCode::PrintLowScale);
    assert_eq!(low_scale.len(), 1);
    assert_eq!(low_scale[0].sheet, Some(SheetId::from("S_LowScale")));
    assert_eq!(low_scale[0].table, None);

    // (b) PRINT_PAGE_OVERFLOW: fires on S_MultiBand & S_Orphan38, NOT on S_Indiv50
    let page_over = by_code(DiagnosticCode::PrintPageOverflow);
    let page_over_sheets: Vec<&str> = page_over
        .iter()
        .map(|d| d.sheet.as_ref().unwrap().as_str())
        .collect();
    assert_eq!(page_over_sheets, vec!["S_MultiBand", "S_Orphan38"]);

    // Verify S_Indiv50 still has inline `!` in to_markdown("layout") but NO PRINT_PAGE_OVERFLOW diagnostic
    let md_indiv = compiled
        .to_markdown(&ModelMarkdownOptions {
            detail: ModelMarkdownDetail::Layout,
            sheets: Some(vec![SheetId::from("S_Indiv50")]),
            ..Default::default()
        })
        .unwrap();
    assert!(md_indiv.contains("pg!)") || md_indiv.contains("pg!,"));
    assert!(!md_indiv.contains("PRINT_PAGE_OVERFLOW"));

    // (c) SUBTITLE_OVERFLOW: fires on SubClip & SubEdgeOver, NOT on SubCleanSpill
    let sub_over = by_code(DiagnosticCode::SubtitleOverflow);
    let sub_tables: Vec<&str> = sub_over
        .iter()
        .map(|d| d.table.as_ref().unwrap().as_str())
        .collect();
    assert_eq!(sub_tables, vec!["SubClip", "SubEdgeOver"]);

    // Verify SubCleanSpill still shows inline geometry marker sub:1(20ch>w) in to_markdown("layout")
    let md_sub = compiled
        .to_markdown(&ModelMarkdownOptions {
            detail: ModelMarkdownDetail::Layout,
            sheets: Some(vec![SheetId::from("S_Subtitles")]),
            ..Default::default()
        })
        .unwrap();
    let clean_line = md_sub
        .lines()
        .find(|l| l.contains("`SubCleanSpill` ["))
        .unwrap();
    assert!(clean_line.contains("sub:1(20ch>w)"));
    assert!(md_sub.contains("## Diagnostics"));
    assert!(md_sub.contains("SUBTITLE_OVERFLOW"));

    // (d) HEADER_CLIP on both auto and grid
    let hdr_clips = by_code(DiagnosticCode::HeaderClip);
    let hdr_tables: Vec<&str> = hdr_clips
        .iter()
        .map(|d| d.table.as_ref().unwrap().as_str())
        .collect();
    assert_eq!(hdr_tables, vec!["HdrAuto", "HdrGrid"]);

    // (e) GRID_MEASURE_TEXT_INFLATION fires ONLY on r_long_txt (not r_short_txt)
    let inf = by_code(DiagnosticCode::GridMeasureTextInflation);
    assert_eq!(inf.len(), 1);
    assert_eq!(
        inf[0].coordinate,
        Some(CellId::new("GridInf", "r_long_txt", "m1"))
    );

    // Layout markdown scoping parity: table-only filter omits sheet-level PRINT_LOW_SCALE; sheet filter includes it
    let md_tbl_only = compiled
        .to_markdown(&ModelMarkdownOptions {
            detail: ModelMarkdownDetail::Layout,
            tables: Some(vec![TableId::from("LowScaleTbl")]),
            ..Default::default()
        })
        .unwrap();
    assert!(!md_tbl_only.contains("PRINT_LOW_SCALE"));
    let md_sheet = compiled
        .to_markdown(&ModelMarkdownOptions {
            detail: ModelMarkdownDetail::Layout,
            sheets: Some(vec![SheetId::from("S_LowScale")]),
            ..Default::default()
        })
        .unwrap();
    assert!(md_sheet.contains("PRINT_LOW_SCALE"));
}

#[test]
fn test_scenario_7_formula_complexity_vector_overrides_and_unreferenced_inputs() {
    // Table 1: Formula complexity (a) SUM range 50 rows, (b) 21-ref chain, (c) >500 UTF-16 lowered formula
    let mut fc = TableSpec::new("FC", "Formula Complexity");
    fc.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    for i in 1..=50 {
        fc.rows
            .push(RowSpec::new(format!("r{i}")).with_cell("c1", CellInput::number(i as f64)));
    }
    fc.rows.push(
        RowSpec::new("sum_range")
            .with_cell("c1", CellInput::formula(r#"SUM(FC["r1".."r50", @col])"#)),
    );
    let chain_21 = (1..=21)
        .map(|i| format!(r#"FC["r{i}", @col]"#))
        .collect::<Vec<_>>()
        .join(" + ");
    fc.rows
        .push(RowSpec::new("chain_21").with_cell("c1", CellInput::formula(chain_21)));
    let seg = "x".repeat(200);
    fc.rows.push(RowSpec::new("long_utf16").with_cell(
        "c1",
        CellInput::formula(format!(r#"CHOOSE(1, "{seg}", "{seg}", "{seg}")"#)),
    ));

    // Table 2: Vector literal overrides (row.expr with descriptor column between measures)
    let mut vo = TableSpec::new("VO", "Vector Row Overrides");
    vo.columns = vec![
        ColumnSpec::new("m1").with_header("M1"),
        ColumnSpec::descriptor("desc", "Desc"),
        ColumnSpec::new("m2").with_header("M2"),
        ColumnSpec::new("m3").with_header("M3"),
        ColumnSpec::new("m4").with_header("M4"),
    ];
    vo.rows = vec![
        RowSpec::new("flf")
            .with_expr("10")
            .with_cell("desc", "d")
            .with_cell("m2", 99.0),
        RowSpec::new("fllf")
            .with_expr("10")
            .with_cell("desc", "d")
            .with_cell("m2", 99.0)
            .with_cell("m3", 88.0),
        RowSpec::new("lff")
            .with_expr("10")
            .with_cell("desc", "d")
            .with_cell("m1", 99.0),
        RowSpec::new("ffl")
            .with_expr("10")
            .with_cell("desc", "d")
            .with_cell("m4", 99.0),
        RowSpec::new("fnullf")
            .with_expr("10")
            .with_cell("desc", "d")
            .with_cell("m2", CellInput::Literal(ValueLiteral::Null)),
    ];

    // Table 2b: col.expr interior literal override + row.expr/col.expr intersection dedup
    let mut vo_col = TableSpec::new("VOCol", "Vector Col & Intersection Overrides");
    vo_col.columns = vec![
        ColumnSpec::new("m1").with_header("M1"),
        ColumnSpec::new("m2").with_header("M2").with_expr("100"),
        ColumnSpec::new("m3").with_header("M3"),
    ];
    vo_col.rows = vec![
        RowSpec::new("r1").with_cell("m1", 1.0).with_cell("m3", 1.0),
        // Interior literal override for col.expr on m2
        RowSpec::new("r2")
            .with_cell("m1", 2.0)
            .with_cell("m2", 77.0)
            .with_cell("m3", 2.0),
        // Intersection of row.expr and col.expr on m2 (m1=F, m2=L, m3=F AND r1=F, r3=L, r4=F) -> must emit ONCE!
        RowSpec::new("r3").with_expr("10").with_cell("m2", 55.0),
        RowSpec::new("r4").with_cell("m1", 4.0).with_cell("m3", 4.0),
    ];

    // Table 3 & 4: Unreferenced inputs across Inputs and Display
    let mut inputs = TableSpec::new("Inputs", "Assumptions");
    inputs.columns = vec![ColumnSpec::new("v").with_header("Val")];
    inputs.rows = vec![
        RowSpec::new("used").with_cell("v", 10.0),
        RowSpec::new("unused_a").with_cell("v", 20.0),
        RowSpec::new("unused_null").with_cell("v", CellInput::Literal(ValueLiteral::Null)),
    ];

    let mut display = TableSpec::new("Display", "Output");
    display.columns = vec![ColumnSpec::new("v").with_header("Val")];
    display.rows = vec![
        RowSpec::new("calc").with_cell("v", CellInput::formula(r#"Inputs["used", "v"] * 2"#)),
        RowSpec::new("display_lit").with_cell("v", 999.0),
    ];

    let manifest = simple_manifest(
        "LintModel",
        "Main",
        &["FC", "VO", "VOCol", "Inputs", "Display"],
    );
    let compiled = Compiler::compile(&manifest, &[fc, vo, vo_col, inputs, display]).unwrap();

    // Formula complexity: sum_range NOT flagged; chain_21 and long_utf16 ARE flagged
    let fc_diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::FormulaComplexity]),
            ..Default::default()
        })
        .unwrap();
    let fc_coords: Vec<CellId> = fc_diags
        .iter()
        .map(|d| d.coordinate.clone().unwrap())
        .collect();
    assert_eq!(
        fc_coords,
        vec![
            CellId::new("FC", "chain_21", "c1"),
            CellId::new("FC", "long_utf16", "c1"),
        ]
    );

    // Vector literal overrides: exact set (only interior overrides, intersection deduplicated)
    let vo_diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::VectorLiteralOverride]),
            ..Default::default()
        })
        .unwrap();
    let vo_coords: Vec<CellId> = vo_diags
        .iter()
        .map(|d| d.coordinate.clone().unwrap())
        .collect();
    assert_eq!(
        vo_coords,
        vec![
            CellId::new("VO", "flf", "m2"),
            CellId::new("VO", "fllf", "m2"),
            CellId::new("VO", "fllf", "m3"),
            CellId::new("VOCol", "r2", "m2"),
            CellId::new("VOCol", "r3", "m2"),
        ]
    );

    // Unreferenced inputs: never emitted by default, emitted only for input_tables=["Inputs"]
    assert!(
        compiled
            .diagnostics(&DiagnosticFilter {
                codes: Some(vec![DiagnosticCode::UnreferencedInput]),
                ..Default::default()
            })
            .unwrap()
            .is_empty()
    );
    let unref_query = compiled
        .unreferenced_inputs(None, Some(&[TableId::from("Inputs")]))
        .unwrap();
    assert_eq!(unref_query, vec![CellId::new("Inputs", "unused_a", "v")]);

    let unref_diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::UnreferencedInput]),
            input_tables: Some(vec![TableId::from("Inputs")]),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(unref_diags.len(), 1);
    assert_eq!(
        unref_diags[0].coordinate,
        Some(CellId::new("Inputs", "unused_a", "v"))
    );

    let report_with_inputs = compiled
        .check(&CheckOptions {
            input_tables: Some(vec![TableId::from("Inputs")]),
        })
        .unwrap();
    let unref_item = report_with_inputs
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::UnreferencedInput)
        .unwrap();
    assert_eq!(unref_item.count, 1);
    assert_eq!(
        unref_item.next_action,
        NextAction::UnreferencedInputs {
            tables: vec![TableId::from("Inputs")],
        }
    );
}

#[test]
fn test_scenario_8_disjoint_summary_counts_notes_and_uniform_json() {
    let mut tbl = TableSpec::new("SummaryTbl", "Summary & Notes");
    tbl.columns = vec![
        ColumnSpec::descriptor("desc", "Desc"),
        ColumnSpec::new("m1").with_header("M1"),
        ColumnSpec::new("m2").with_header("M2"),
    ];
    tbl.rows = vec![
        RowSpec::from(SectionHeaderRowSpec::new("Sec").with_note("Section note")),
        RowSpec::new("r1")
            .with_cell("desc", "Label") // descriptor_cells (1)
            .with_cell("m1", 10.0) // measure_inputs (1)
            .with_cell("m2", "Text"), // measure_inputs (2)
        RowSpec::new("r2")
            .with_cell("desc", CellInput::Literal(ValueLiteral::Null)) // empty_cells (1)
            .with_cell("m1", true) // measure_inputs (3)
            .with_cell("m2", CellInput::Literal(ValueLiteral::Null)), // empty_cells (2)
        RowSpec::new("r3")
            .with_cell("desc", CellInput::formula(r#""Dyn""#)) // formula_cells (1) — formula > descriptor!
            .with_cell(
                "m1",
                CellInput::Detailed(DetailedCellInput {
                    expr: Some(r#"SummaryTbl["r1", "m1"] * 2"#.to_string()),
                    note: Some("Cell note on m1".to_string()),
                    ..Default::default()
                }),
            ) // formula_cells (2)
            .with_cell("m2", CellInput::formula("1 / 0")), // formula_cells (3) + RUNTIME_ERROR
    ];

    let compiled = Compiler::compile(
        &simple_manifest("SumModel", "Main", &["SummaryTbl"]),
        &[tbl],
    )
    .unwrap();

    let summary = compiled.summary();
    assert_eq!(summary.total_cells, 9);
    assert_eq!(summary.total_measure_inputs, 3);
    assert_eq!(summary.total_formula_cells, 3);
    assert_eq!(summary.total_descriptor_cells, 1);
    assert_eq!(summary.total_empty_cells, 2);
    assert_eq!(
        summary.total_measure_inputs
            + summary.total_formula_cells
            + summary.total_descriptor_cells
            + summary.total_empty_cells,
        summary.total_cells
    );

    let ts = &summary.sheets[0].tables[0];
    assert_eq!(ts.cell_count, 9);
    assert_eq!(ts.measure_inputs, 3);
    assert_eq!(ts.formula_cells, 3);
    assert_eq!(ts.descriptor_cells, 1);
    assert_eq!(ts.empty_cells, 2);

    let report = compiled.check(&CheckOptions::default()).unwrap();
    assert_eq!(summary.error_count, report.error_count);
    assert_eq!(summary.root_error_count, report.root_error_count);
    assert_eq!(summary.warning_count, report.warning_count);
    assert_eq!(
        summary
            .diagnostics_by_code
            .get(&DiagnosticCode::RuntimeError),
        Some(&1)
    );
    assert_eq!(summary.diagnostics_by_code.len(), 1); // sparse

    // Notes exposed on RowInspection and TableCellInfo
    let inspected = compiled
        .inspect_table(&TableId::from("SummaryTbl"))
        .unwrap();
    assert_eq!(inspected.rows[0].note.as_deref(), Some("Section note"));
    assert_eq!(inspected.rows[1].note, None);
    assert_eq!(
        inspected.cells[&CellId::new("SummaryTbl", "r3", "m1")]
            .note
            .as_deref(),
        Some("Cell note on m1")
    );
    assert_eq!(
        inspected.cells[&CellId::new("SummaryTbl", "r3", "m2")].note,
        None
    );

    // Uniform JSON serialization: zero skipped fields on CellError, Diagnostic, CheckItem, NextAction
    let cell_err_json = serde_json::to_value(&compiled.errors()[0]).unwrap();
    let cell_err_obj = cell_err_json.as_object().unwrap();
    for key in [
        "coordinate",
        "sheet",
        "physical_address",
        "error",
        "origin",
        "root_causes",
        "formula_expr",
        "excel_formula",
    ] {
        assert!(
            cell_err_obj.contains_key(key),
            "CellError missing key {key}"
        );
    }

    let diag_json =
        serde_json::to_value(&compiled.diagnostics(&DiagnosticFilter::default()).unwrap()[0])
            .unwrap();
    let diag_obj = diag_json.as_object().unwrap();
    for key in [
        "code",
        "severity",
        "origin",
        "excel_error",
        "is_explicit_na",
        "sheet",
        "table",
        "coordinate",
        "physical_address",
        "root_causes",
        "message",
    ] {
        assert!(diag_obj.contains_key(key), "Diagnostic missing key {key}");
    }

    let item_json = serde_json::to_value(&report.items[0]).unwrap();
    let item_obj = item_json.as_object().unwrap();
    for key in [
        "code",
        "severity",
        "count",
        "root_count",
        "affected_targets",
        "truncated_count",
        "next_action",
    ] {
        assert!(item_obj.contains_key(key), "CheckItem missing key {key}");
    }
    let action_obj = item_obj["next_action"].as_object().unwrap();
    for key in [
        "kind",
        "codes",
        "severity",
        "roots_only",
        "sheets",
        "tables",
    ] {
        assert!(
            action_obj.contains_key(key),
            "NextAction::Diagnostics missing key {key}"
        );
    }
}

#[test]
fn test_scenario_9_dependency_tree_fixes_max_depth_flat_and_formula_expr() {
    // 4-hop diamond: a -> b, c -> d -> e
    let mut tbl = TableSpec::new("Dag", "Diamond");
    tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    tbl.rows = vec![
        RowSpec::new("a").with_cell("v", 10.0),
        RowSpec::new("b").with_cell("v", CellInput::formula(r#"Dag["a", "v"] + 1"#)),
        RowSpec::new("c").with_cell("v", CellInput::formula(r#"Dag["a", "v"] + 2"#)),
        RowSpec::new("d").with_cell("v", CellInput::formula(r#"Dag["b", "v"] + Dag["c", "v"]"#)),
        RowSpec::new("e").with_cell("v", CellInput::formula(r#"Dag["d", "v"] * 2"#)),
    ];

    // Asymmetric DAG for MaxDepth non-blocking shallower path:
    // root -> deep1 -> shared -> leaf  (deep1 appears before shared so shared is first hit at depth 2 = MaxDepth)
    // root -> shared -> leaf           (shared then hit at depth 1 -> MUST expand leaf!)
    let mut asym = TableSpec::new("Asym", "Asymmetric");
    asym.columns = vec![ColumnSpec::new("v").with_header("V")];
    asym.rows = vec![
        RowSpec::new("leaf").with_cell("v", 1.0),
        RowSpec::new("shared").with_cell("v", CellInput::formula(r#"Asym["leaf", "v"] + 1"#)),
        RowSpec::new("deep1").with_cell("v", CellInput::formula(r#"Asym["shared", "v"] + 1"#)),
        RowSpec::new("root").with_cell(
            "v",
            CellInput::formula(r#"Asym["deep1", "v"] + Asym["shared", "v"]"#),
        ),
    ];

    let compiled = Compiler::compile(
        &simple_manifest("DagModel", "Main", &["Dag", "Asym"]),
        &[tbl, asym],
    )
    .unwrap();

    let cell = |t: &str, r: &str| CellId::new(t, r, "v");

    // True full-DAG transitive_count even with recursive=false and max_depth=1
    let e_direct = compiled
        .precedents_of(
            &cell("Dag", "e"),
            &DependencyTraceOptions {
                recursive: Some(false),
                max_depth: None,
                format: DependencyTraceFormat::Tree,
            },
        )
        .unwrap();
    assert_eq!(e_direct.transitive_count, 4);
    assert_eq!(e_direct.nodes.len(), 1);
    assert_eq!(e_direct.nodes[0].cell_id, cell("Dag", "d"));
    assert_eq!(e_direct.nodes[0].depth, 1);
    assert_eq!(e_direct.nodes[0].truncation, DependencyTruncation::MaxDepth);
    assert_eq!(
        e_direct.nodes[0].formula_expr.as_deref(),
        Some(r#"Dag["b", "v"] + Dag["c", "v"]"#)
    );

    // Repeated leaf `a` in precedents_of(d, recursive=true): first None, second AlreadyExpanded
    let d_rec = compiled
        .precedents_of(
            &cell("Dag", "d"),
            &DependencyTraceOptions {
                recursive: Some(true),
                max_depth: None,
                format: DependencyTraceFormat::Tree,
            },
        )
        .unwrap();
    assert_eq!(d_rec.transitive_count, 3);
    assert_eq!(d_rec.nodes.len(), 2);
    let a_first = &d_rec.nodes[0].children[0];
    let a_second = &d_rec.nodes[1].children[0];
    assert_eq!(a_first.cell_id, cell("Dag", "a"));
    assert_eq!(a_first.depth, 2);
    assert_eq!(a_first.truncation, DependencyTruncation::None);
    assert_eq!(a_first.formula_expr, None); // literal node
    assert_eq!(a_second.cell_id, cell("Dag", "a"));
    assert_eq!(a_second.depth, 2);
    assert_eq!(a_second.truncation, DependencyTruncation::AlreadyExpanded);

    // Dependents of `a` with max_depth=2 (recursive omitted -> implies traversal up to depth 2)
    let a_d2 = compiled
        .dependents_of(
            &cell("Dag", "a"),
            &DependencyTraceOptions {
                recursive: None,
                max_depth: Some(2),
                format: DependencyTraceFormat::Tree,
            },
        )
        .unwrap();
    assert_eq!(a_d2.transitive_count, 4);
    // b -> d (stopped at max_depth=2 because d -> e exists -> MaxDepth), c -> d (also MaxDepth since d wasn't expanded!)
    assert_eq!(a_d2.nodes[0].children[0].cell_id, cell("Dag", "d"));
    assert_eq!(
        a_d2.nodes[0].children[0].truncation,
        DependencyTruncation::MaxDepth
    );

    // Asymmetric DAG: precedents_of(root, max_depth=2)
    // Branch 1: deep1 (d=1) -> shared (d=2, MaxDepth, NOT inserted into expanded)
    // Branch 2: shared (d=1, None, expands leaf at d=2!)
    let asym_d2 = compiled
        .precedents_of(
            &cell("Asym", "root"),
            &DependencyTraceOptions {
                recursive: Some(true),
                max_depth: Some(2),
                format: DependencyTraceFormat::Tree,
            },
        )
        .unwrap();
    assert_eq!(asym_d2.transitive_count, 3);
    assert_eq!(asym_d2.nodes[0].cell_id, cell("Asym", "deep1"));
    assert_eq!(asym_d2.nodes[0].children[0].cell_id, cell("Asym", "shared"));
    assert_eq!(
        asym_d2.nodes[0].children[0].truncation,
        DependencyTruncation::MaxDepth
    );
    assert_eq!(asym_d2.nodes[1].cell_id, cell("Asym", "shared"));
    assert_eq!(asym_d2.nodes[1].truncation, DependencyTruncation::None);
    assert_eq!(asym_d2.nodes[1].children.len(), 1);
    assert_eq!(asym_d2.nodes[1].children[0].cell_id, cell("Asym", "leaf"));

    // Flat mode: BFS order, unique nodes, depth, children=[], final-reached-set MaxDepth
    let flat_e = compiled
        .precedents_of(
            &cell("Dag", "e"),
            &DependencyTraceOptions {
                recursive: None,
                max_depth: Some(2),
                format: DependencyTraceFormat::Flat,
            },
        )
        .unwrap();
    assert_eq!(flat_e.transitive_count, 4);
    assert_eq!(flat_e.nodes.len(), 3); // d (d=1), b (d=2), c (d=2)
    assert_eq!(flat_e.nodes[0].cell_id, cell("Dag", "d"));
    assert_eq!(flat_e.nodes[0].depth, 1);
    assert_eq!(flat_e.nodes[0].truncation, DependencyTruncation::None);
    assert!(flat_e.nodes[0].children.is_empty());
    assert_eq!(flat_e.nodes[1].cell_id, cell("Dag", "b"));
    assert_eq!(flat_e.nodes[1].depth, 2);
    assert_eq!(flat_e.nodes[1].truncation, DependencyTruncation::MaxDepth); // a unreached
    assert!(flat_e.nodes[1].children.is_empty());
    assert_eq!(flat_e.nodes[2].cell_id, cell("Dag", "c"));
    assert_eq!(flat_e.nodes[2].depth, 2);
    assert_eq!(flat_e.nodes[2].truncation, DependencyTruncation::MaxDepth);

    // Flat mode final-reached-set exemption on shortcut diamond Asym["root"] with max_depth=1:
    // Both deep1 and shared are reached at depth 1; deep1's only precedent (`shared`) IS in the
    // final reached set -> truncation: None, while shared's precedent (`leaf`) is NOT -> MaxDepth!
    let flat_asym_d1 = compiled
        .precedents_of(
            &cell("Asym", "root"),
            &DependencyTraceOptions {
                recursive: None,
                max_depth: Some(1),
                format: DependencyTraceFormat::Flat,
            },
        )
        .unwrap();
    assert_eq!(flat_asym_d1.transitive_count, 3);
    assert_eq!(flat_asym_d1.nodes.len(), 2);
    assert_eq!(flat_asym_d1.nodes[0].cell_id, cell("Asym", "deep1"));
    assert_eq!(flat_asym_d1.nodes[0].depth, 1);
    assert_eq!(flat_asym_d1.nodes[0].truncation, DependencyTruncation::None);
    assert!(flat_asym_d1.nodes[0].children.is_empty());
    assert_eq!(flat_asym_d1.nodes[1].cell_id, cell("Asym", "shared"));
    assert_eq!(flat_asym_d1.nodes[1].depth, 1);
    assert_eq!(
        flat_asym_d1.nodes[1].truncation,
        DependencyTruncation::MaxDepth
    );
    assert!(flat_asym_d1.nodes[1].children.is_empty());

    // Flat mode full traversal on asym: shared is at depth 1 (min hop distance), deep1 at depth 1, leaf at depth 2
    let flat_asym = compiled
        .precedents_of(
            &cell("Asym", "root"),
            &DependencyTraceOptions {
                recursive: Some(true),
                max_depth: None,
                format: DependencyTraceFormat::Flat,
            },
        )
        .unwrap();
    assert_eq!(flat_asym.nodes.len(), 3);
    assert_eq!(flat_asym.nodes[0].cell_id, cell("Asym", "deep1"));
    assert_eq!(flat_asym.nodes[0].depth, 1);
    assert_eq!(flat_asym.nodes[1].cell_id, cell("Asym", "shared"));
    assert_eq!(flat_asym.nodes[1].depth, 1);
    assert_eq!(flat_asym.nodes[2].cell_id, cell("Asym", "leaf"));
    assert_eq!(flat_asym.nodes[2].depth, 2);
    assert!(
        flat_asym
            .nodes
            .iter()
            .all(|n| n.truncation == DependencyTruncation::None && n.children.is_empty())
    );

    // Validation errors -> InspectionError::InvalidOption -> ErrorDiagnostic::SpecificationError
    for bad in [
        DependencyTraceOptions {
            recursive: None,
            max_depth: Some(0),
            format: DependencyTraceFormat::Tree,
        },
        DependencyTraceOptions {
            recursive: Some(false),
            max_depth: Some(2),
            format: DependencyTraceFormat::Tree,
        },
    ] {
        let err = compiled.precedents_of(&cell("Dag", "e"), &bad).unwrap_err();
        assert!(matches!(err, InspectionError::InvalidOption { .. }));
        assert!(matches!(
            err.diagnostic(),
            ErrorDiagnostic::SpecificationError { table: None, .. }
        ));
    }
    // (recursive=false, max_depth=1) is allowed
    assert!(
        compiled
            .precedents_of(
                &cell("Dag", "e"),
                &DependencyTraceOptions {
                    recursive: Some(false),
                    max_depth: Some(1),
                    format: DependencyTraceFormat::Tree,
                },
            )
            .is_ok()
    );
}

#[test]
fn test_scenario_10_filter_and_serde_validation() {
    let mut tbl = TableSpec::new("T", "T");
    tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    tbl.rows = vec![RowSpec::new("r1").with_cell("c1", 1.0)];
    let compiled = Compiler::compile(&simple_manifest("ValModel", "Main", &["T"]), &[tbl]).unwrap();

    // Unknown sheet / table -> InspectionError
    assert_eq!(
        compiled
            .diagnostics(&DiagnosticFilter {
                sheets: Some(vec![SheetId::from("NoSheet")]),
                ..Default::default()
            })
            .unwrap_err(),
        InspectionError::SheetNotFound(SheetId::from("NoSheet"))
    );
    assert_eq!(
        compiled
            .diagnostics(&DiagnosticFilter {
                tables: Some(vec![TableId::from("NoTable")]),
                ..Default::default()
            })
            .unwrap_err(),
        InspectionError::TableNotFound(TableId::from("NoTable"))
    );
    assert_eq!(
        compiled
            .check(&CheckOptions {
                input_tables: Some(vec![TableId::from("NoTable")]),
            })
            .unwrap_err(),
        InspectionError::TableNotFound(TableId::from("NoTable"))
    );
    assert_eq!(
        compiled
            .unreferenced_inputs(Some(&[SheetId::from("NoSheet")]), None)
            .unwrap_err(),
        InspectionError::SheetNotFound(SheetId::from("NoSheet"))
    );
    assert_eq!(
        compiled
            .unreferenced_inputs(None, Some(&[TableId::from("NoTable")]))
            .unwrap_err(),
        InspectionError::TableNotFound(TableId::from("NoTable"))
    );

    // Empty allowlists return empty results
    assert!(
        compiled
            .diagnostics(&DiagnosticFilter {
                sheets: Some(vec![]),
                ..Default::default()
            })
            .unwrap()
            .is_empty()
    );
    assert!(
        compiled
            .unreferenced_inputs(Some(&[]), None)
            .unwrap()
            .is_empty()
    );

    // Serde deny_unknown_fields and unknown enum variants fail
    assert!(serde_json::from_str::<CheckOptions>(r#"{"unknown": true}"#).is_err());
    assert!(serde_json::from_str::<DiagnosticFilter>(r#"{"bad_key": 1}"#).is_err());
    assert!(serde_json::from_str::<DiagnosticFilter>(r#"{"severity": "fatal"}"#).is_err());
    assert!(serde_json::from_str::<DiagnosticFilter>(r#"{"codes": ["NOT_A_CODE"]}"#).is_err());
    assert!(serde_json::from_str::<DependencyTraceOptions>(r#"{"format": "graph"}"#).is_err());
    assert!(serde_json::from_str::<DependencyTraceOptions>(r#"{"extra": 1}"#).is_err());
}

#[test]
fn test_vector_literal_override_formula_anchors() {
    // Row vector cases (`row.expr`) with 0D formula overrides at boundaries
    let mut row_tbl = TableSpec::new("VORow", "Row Formula Anchors");
    row_tbl.columns = vec![
        ColumnSpec::new("m1").with_header("M1"),
        ColumnSpec::new("m2").with_header("M2"),
        ColumnSpec::new("m3").with_header("M3"),
        ColumnSpec::new("m4").with_header("M4"),
    ];
    row_tbl.rows = vec![
        // F_0D -> L -> F_inherited -> F_inherited: m2 flagged
        RowSpec::new("f0d_l_finh")
            .with_expr("10")
            .with_cell("m1", CellInput::formula("1 + 1"))
            .with_cell("m2", 99.0),
        // F_inherited -> F_inherited -> L -> F_0D: m3 flagged
        RowSpec::new("finh_l_f0d")
            .with_expr("10")
            .with_cell("m3", 88.0)
            .with_cell("m4", CellInput::formula("2 + 2")),
        // L -> F_0D -> F_inherited -> F_inherited (historical -> bridge -> forecast): clean
        RowSpec::new("l_f0d_finh")
            .with_expr("10")
            .with_cell("m1", 1.0)
            .with_cell("m2", CellInput::formula("1 + 1")),
        // F_0D -> Null -> F_inherited -> F_inherited: clean (null excluded)
        RowSpec::new("f0d_null_finh")
            .with_expr("10")
            .with_cell("m1", CellInput::formula("1 + 1"))
            .with_cell("m2", CellInput::Literal(ValueLiteral::Null)),
        // 100%-overridden row.expr (F_0D, L, F_0D, F_0D with zero inherited cells): clean
        RowSpec::new("all_overridden")
            .with_expr("10")
            .with_cell("m1", CellInput::formula("1 + 1"))
            .with_cell("m2", 77.0)
            .with_cell("m3", CellInput::formula("3 + 3"))
            .with_cell("m4", CellInput::formula("4 + 4")),
    ];

    // Column vector cases (`col.expr`) with 0D formula overrides at boundaries
    let mut col_tbl = TableSpec::new("VOColAnchor", "Col Formula Anchors");
    col_tbl.columns = vec![
        ColumnSpec::new("c_f0d_l_finh")
            .with_header("C1")
            .with_expr("100"),
        ColumnSpec::new("c_finh_l_f0d")
            .with_header("C2")
            .with_expr("100"),
        ColumnSpec::new("c_l_f0d_finh")
            .with_header("C3")
            .with_expr("100"),
        ColumnSpec::new("c_all_overridden")
            .with_header("C4")
            .with_expr("100"),
    ];
    col_tbl.rows = vec![
        RowSpec::new("r1")
            .with_cell("c_f0d_l_finh", CellInput::formula("1 + 1"))
            .with_cell("c_l_f0d_finh", 1.0)
            .with_cell("c_all_overridden", CellInput::formula("1 + 1")),
        RowSpec::new("r2")
            .with_cell("c_f0d_l_finh", 55.0)
            .with_cell("c_finh_l_f0d", 44.0)
            .with_cell("c_l_f0d_finh", CellInput::formula("2 + 2"))
            .with_cell("c_all_overridden", 33.0),
        RowSpec::new("r3")
            .with_cell("c_finh_l_f0d", CellInput::formula("3 + 3"))
            .with_cell("c_all_overridden", CellInput::formula("3 + 3")),
    ];

    let manifest = simple_manifest("AnchorModel", "Main", &["VORow", "VOColAnchor"]);
    let compiled = Compiler::compile(&manifest, &[row_tbl, col_tbl]).unwrap();

    let vo_diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::VectorLiteralOverride]),
            ..Default::default()
        })
        .unwrap();
    let vo_coords: Vec<CellId> = vo_diags
        .iter()
        .map(|d| d.coordinate.clone().unwrap())
        .collect();
    assert_eq!(
        vo_coords,
        vec![
            CellId::new("VORow", "f0d_l_finh", "m2"),
            CellId::new("VORow", "finh_l_f0d", "m3"),
            CellId::new("VOColAnchor", "r2", "c_f0d_l_finh"),
            CellId::new("VOColAnchor", "r2", "c_finh_l_f0d"),
        ]
    );
}
