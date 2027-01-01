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
    BandSpec, ColId, FormatPreset, LaneSpec, PageOrientation, PaperSize, PrintFitMode,
    ProjectManifest, RowId, SemanticStyle, SheetId, SheetLayoutSpec, SheetPrintSpec, SheetSpec,
    TableId, ThemeSpec,
};
use f8_core::value::{CellValue, ExcelError, ValueType};
use indexmap::IndexMap;

mod fixtures;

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
    // Row vector cases (`row.expr`): only inherited vector cells anchor interior bounds;
    // boundary 0D formula overrides (historical reconstructions, trailing totals) do not bracket literals.
    let mut row_tbl = TableSpec::new("VORow", "Row Formula Anchors");
    row_tbl.columns = vec![
        ColumnSpec::new("m1").with_header("M1"),
        ColumnSpec::new("m2").with_header("M2"),
        ColumnSpec::new("m3").with_header("M3"),
        ColumnSpec::new("m4").with_header("M4"),
    ];
    row_tbl.rows = vec![
        // F_0D -> L -> F_inherited -> F_inherited (historical reconstruction -> actual -> forecast): clean
        RowSpec::new("f0d_l_finh")
            .with_expr("10")
            .with_cell("m1", CellInput::formula("1 + 1"))
            .with_cell("m2", 99.0),
        // F_inherited -> F_inherited -> L -> F_0D (forecast -> literal -> trailing 0D total): clean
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
        // F_0D -> F_inherited -> L -> F_inherited: strictly interior to inherited span -> m3 flagged
        RowSpec::new("f0d_finh_l_finh")
            .with_expr("10")
            .with_cell("m1", CellInput::formula("1 + 1"))
            .with_cell("m3", 66.0),
        // F_inherited -> L -> F_0D -> F_inherited: strictly interior to inherited span -> m2 flagged
        RowSpec::new("finh_l_f0d_finh")
            .with_expr("10")
            .with_cell("m2", 55.0)
            .with_cell("m3", CellInput::formula("3 + 3")),
    ];

    // Column vector cases (`col.expr`): symmetric inherited-only boundary semantics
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
        ColumnSpec::new("c_f0d_finh_l_finh")
            .with_header("C5")
            .with_expr("100"),
    ];
    col_tbl.rows = vec![
        RowSpec::new("r1")
            .with_cell("c_f0d_l_finh", CellInput::formula("1 + 1"))
            .with_cell("c_l_f0d_finh", 1.0)
            .with_cell("c_all_overridden", CellInput::formula("1 + 1"))
            .with_cell("c_f0d_finh_l_finh", CellInput::formula("1 + 1")),
        RowSpec::new("r2")
            .with_cell("c_f0d_l_finh", 55.0)
            .with_cell("c_finh_l_f0d", 44.0)
            .with_cell("c_l_f0d_finh", CellInput::formula("2 + 2"))
            .with_cell("c_all_overridden", 33.0),
        RowSpec::new("r3")
            .with_cell("c_finh_l_f0d", CellInput::formula("3 + 3"))
            .with_cell("c_all_overridden", CellInput::formula("3 + 3"))
            .with_cell("c_f0d_finh_l_finh", 22.0),
        RowSpec::new("r4")
            .with_cell("c_finh_l_f0d", CellInput::formula("4 + 4"))
            .with_cell("c_all_overridden", CellInput::formula("4 + 4")),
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
            CellId::new("VORow", "f0d_finh_l_finh", "m3"),
            CellId::new("VORow", "finh_l_f0d_finh", "m2"),
            CellId::new("VOColAnchor", "r3", "c_f0d_finh_l_finh"),
        ]
    );
}

#[test]
fn test_inc3_scenario_4_auto_mixed_column_roles_width_inflation_gating() {
    // Sheet 1 ("AutoInflated"):
    // - Band 1: Lane 1 occupies B..D with stacked WideDescTop + MeasureBelow (same-lane overlap at Col B);
    //   Lane 2 starts at Col F (lane_gap=1 skips Col E) with RightWideDesc at Col F.
    // - Band 2: WideMeasures spans B..G so Col F overlaps RightWideDesc (cross-band multi-lane overlap).
    let mut wide_desc_top = TableSpec::new("WideDescTop", "Wide Desc Top");
    wide_desc_top.columns = vec![
        ColumnSpec::descriptor("item", "Line Item"),
        ColumnSpec::new("m1").with_header("M1"),
        ColumnSpec::new("m2").with_header("M2"),
    ];
    wide_desc_top.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "Very Long Operating Expense Description")
            .with_cell("m1", 10.0)
            .with_cell("m2", 20.0),
    ];

    let mut measure_below = TableSpec::new("MeasureBelow", "Measure Below");
    measure_below.columns = vec![
        ColumnSpec::new("a1").with_header("A1"),
        ColumnSpec::new("a2").with_header("A2"),
    ];
    measure_below.rows = vec![RowSpec::new("r1").with_cell("a1", 1.0).with_cell("a2", 2.0)];

    let mut right_wide_desc = TableSpec::new("RightWideDesc", "Right Wide Desc");
    right_wide_desc.columns = vec![
        ColumnSpec::descriptor("label", "Descriptor Label"),
        ColumnSpec::new("val").with_header("Val"),
    ];
    right_wide_desc.rows = vec![
        RowSpec::new("r1")
            .with_cell("label", "Cross Band Wide Descriptor Label Text")
            .with_cell("val", 5.0),
    ];

    let mut wide_measures = TableSpec::new("WideMeasures", "Wide Measures");
    wide_measures.columns = vec![
        ColumnSpec::descriptor("d", "D"),
        ColumnSpec::new("x1").with_header("X1"),
        ColumnSpec::new("x2").with_header("X2"),
        ColumnSpec::new("x3").with_header("X3"),
        ColumnSpec::new("x4").with_header("X4"),
        ColumnSpec::new("x5").with_header("X5"),
    ];
    wide_measures.rows = vec![
        RowSpec::new("r1")
            .with_cell("d", "Short")
            .with_cell("x1", 1.0)
            .with_cell("x2", 2.0)
            .with_cell("x3", 3.0)
            .with_cell("x4", 4.0)
            .with_cell("x5", 5.0),
    ];

    // Sheet 2 ("AutoNarrow"): narrow descriptor ("Short", final_w == measure_only_w == 12.0) -> 0 warnings
    let mut narrow_desc = TableSpec::new("NarrowDesc", "Narrow Desc");
    narrow_desc.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::new("m1").with_header("M1"),
    ];
    narrow_desc.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "Short")
            .with_cell("m1", 10.0),
    ];

    let mut narrow_measure = TableSpec::new("NarrowMeasure", "Narrow Measure");
    narrow_measure.columns = vec![ColumnSpec::new("v").with_header("V")];
    narrow_measure.rows = vec![RowSpec::new("r1").with_cell("v", 1.0)];

    // Sheet 3 ("GridSheet"): grid sheet with cross-band descriptor/measure overlap -> 0 warnings
    let mut grid_desc = TableSpec::new("GridDesc", "Grid Desc");
    grid_desc.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::new("m1").with_header("M1"),
    ];
    grid_desc.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "Long Grid Descriptor Spanning Multiple Cols")
            .with_cell("m1", 10.0),
    ];

    let mut grid_measure = TableSpec::new("GridMeasure", "Grid Measure");
    grid_measure.columns = vec![ColumnSpec::new("v").with_header("V")];
    grid_measure.rows = vec![RowSpec::new("r1").with_cell("v", 1.0)];

    let manifest = ProjectManifest {
        model_name: "MixedRoleModel".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![
            SheetSpec {
                name: "AutoInflated".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: vec![
                    BandSpec {
                        gap: None,
                        lane_gap: Some(1),
                        page_break_before: false,
                        lanes: vec![
                            LaneSpec {
                                table_gap: None,
                                tables: vec![
                                    TableId::from("WideDescTop"),
                                    TableId::from("MeasureBelow"),
                                ],
                            },
                            LaneSpec {
                                table_gap: None,
                                tables: vec![TableId::from("RightWideDesc")],
                            },
                        ],
                    },
                    BandSpec {
                        gap: None,
                        lane_gap: None,
                        page_break_before: false,
                        lanes: vec![LaneSpec {
                            table_gap: None,
                            tables: vec![TableId::from("WideMeasures")],
                        }],
                    },
                ],
            },
            SheetSpec {
                name: "AutoNarrow".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: SheetSpec::stacked_bands([
                    TableId::from("NarrowDesc"),
                    TableId::from("NarrowMeasure"),
                ]),
            },
            SheetSpec {
                name: "GridSheet".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Grid {
                    col_width: Some(12.0),
                },
                print: None,
                bands: SheetSpec::stacked_bands([
                    TableId::from("GridDesc"),
                    TableId::from("GridMeasure"),
                ]),
            },
        ],
    };

    let compiled = Compiler::compile(
        &manifest,
        &[
            wide_desc_top,
            measure_below,
            right_wide_desc,
            wide_measures,
            narrow_desc,
            narrow_measure,
            grid_desc,
            grid_measure,
        ],
    )
    .unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::AutoMixedColumnRoles]),
            ..Default::default()
        })
        .unwrap();

    // Expect exactly 2 inflated columns on AutoInflated: Col B (same-lane) and Col F (cross-band multi-lane:
    // Band 1 Lane 1 occupies B..D, lane_gap=1 skips E, so Lane 2 starts at F and overlaps WideMeasures.x4 across B..G).
    assert_eq!(diags.len(), 2);
    for d in &diags {
        assert_eq!(d.code, DiagnosticCode::AutoMixedColumnRoles);
        assert_eq!(d.severity, DiagnosticSeverity::Warning);
        assert_eq!(d.sheet, Some(SheetId::from("AutoInflated")));
        assert_eq!(d.table, None);
        assert_eq!(d.coordinate, None);
    }
    assert!(diags[0].message.contains("Column B"));
    assert!(diags[0].message.contains("WideDescTop.item"));
    assert!(diags[0].message.contains("MeasureBelow.a1"));
    assert!(diags[1].message.contains("Column F"));
    assert!(diags[1].message.contains("RightWideDesc.label"));
    assert!(diags[1].message.contains("WideMeasures.x4"));

    // Verify check() item uses sheet target and NextAction::Layout
    let report = compiled.check(&CheckOptions::default()).unwrap();
    let item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::AutoMixedColumnRoles)
        .unwrap();
    assert_eq!(item.count, 2);
    assert_eq!(item.severity, DiagnosticSeverity::Warning);
    assert_eq!(item.affected_targets, vec!["AutoInflated"]);
    assert_eq!(
        item.next_action,
        NextAction::Layout {
            sheets: vec![SheetId::from("AutoInflated")],
        }
    );

    // Rendered in to_markdown("layout") under ## Diagnostics
    let layout_md = compiled
        .to_markdown(&ModelMarkdownOptions {
            detail: ModelMarkdownDetail::Layout,
            ..Default::default()
        })
        .unwrap();
    assert!(layout_md.contains("## Diagnostics"));
    assert!(layout_md.contains("`AUTO_MIXED_COLUMN_ROLES` sheet `AutoInflated`"));

    // AutoNarrow and GridSheet emit 0 diagnostics
    assert!(
        compiled
            .diagnostics(&DiagnosticFilter {
                codes: Some(vec![DiagnosticCode::AutoMixedColumnRoles]),
                sheets: Some(vec![
                    SheetId::from("AutoNarrow"),
                    SheetId::from("GridSheet"),
                ]),
                ..Default::default()
            })
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_inc3_scenario_5_stacked_column_misalignment_auto_and_grid() {
    let make_ref_table = |id: &str| {
        let mut t = TableSpec::new(id, id);
        t.columns = vec![
            ColumnSpec::descriptor("item", "Item"),
            ColumnSpec::new("y1").with_header("Y1"),
            ColumnSpec::new("y2").with_header("Y2"),
            ColumnSpec::new("y3").with_header("Y3"),
        ];
        t.rows = vec![
            RowSpec::new("r1")
                .with_cell("item", "Rev")
                .with_cell("y1", 10.0)
                .with_cell("y2", 20.0)
                .with_cell("y3", 30.0),
        ];
        t
    };

    // (a) Auto sheet:
    // - Band 1 Lane 1: AutoRef [desc, y1, y2, y3], AutoSameLaneMis [desc, y2, y3] (omitted y1 spacer -> misaligned!)
    // - Band 1 Lane 2: AutoSideLane [desc, extra, y1, y2, y3] (different start_col -> 0 warnings!)
    // - Band 2 Lane 1: AutoCrossBandMis [desc, extra_desc, y1, y2, y3] (extra desc -> misaligned!),
    //                  AutoAligned [desc, y1, y2, y3] (matches AutoRef -> 0 warnings!),
    //                  AutoOneShared [desc, extra, y1] (only 1 shared measure ColId -> 0 warnings!)
    let auto_ref = make_ref_table("AutoRef");

    let mut auto_same_lane_mis = TableSpec::new("AutoSameLaneMis", "Same Lane Mis");
    auto_same_lane_mis.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
    ];
    auto_same_lane_mis.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "Cost")
            .with_cell("y2", 5.0)
            .with_cell("y3", 6.0),
    ];

    let mut auto_side_lane = TableSpec::new("AutoSideLane", "Side Lane");
    auto_side_lane.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::descriptor("extra", "Extra"),
        ColumnSpec::new("y1").with_header("Y1"),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
    ];
    auto_side_lane.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "Side")
            .with_cell("extra", "X")
            .with_cell("y1", 1.0)
            .with_cell("y2", 2.0)
            .with_cell("y3", 3.0),
    ];

    let mut auto_cross_band_mis = TableSpec::new("AutoCrossBandMis", "Cross Band Mis");
    auto_cross_band_mis.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::descriptor("unit", "Unit"),
        ColumnSpec::new("y1").with_header("Y1"),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
    ];
    auto_cross_band_mis.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "CapEx")
            .with_cell("unit", "$M")
            .with_cell("y1", 1.0)
            .with_cell("y2", 2.0)
            .with_cell("y3", 3.0),
    ];

    let auto_aligned = make_ref_table("AutoAligned");

    let mut auto_one_shared = TableSpec::new("AutoOneShared", "One Shared");
    auto_one_shared.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::descriptor("extra", "Extra"),
        ColumnSpec::new("y1").with_header("Y1"),
    ];
    auto_one_shared.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "Single")
            .with_cell("extra", "X")
            .with_cell("y1", 1.0),
    ];

    // Grid sheet:
    // - Band 1 Lane 1: GridRef [desc, y1, y2, y3], GridSameLaneMis [desc, y2, y3] (omitted spacer -> misaligned!)
    // - Band 2 Lane 1: GridCrossBandMis [desc, gutter, y1, y2, y3] (extra gutter -> misaligned!),
    //                  GridAlignedWithSpacer [desc, gutter, y2, y3] (spacer aligns y2/y3 with GridRef -> 0 warnings!)
    let grid_ref = make_ref_table("GridRef");

    let mut grid_same_lane_mis = TableSpec::new("GridSameLaneMis", "Grid Same Lane Mis");
    grid_same_lane_mis.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
    ];
    grid_same_lane_mis.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "Cost")
            .with_cell("y2", 5.0)
            .with_cell("y3", 6.0),
    ];

    let mut grid_cross_band_mis = TableSpec::new("GridCrossBandMis", "Grid Cross Band Mis");
    grid_cross_band_mis.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::gutter(),
        ColumnSpec::new("y1").with_header("Y1"),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
    ];
    grid_cross_band_mis.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "DA")
            .with_cell("y1", 1.0)
            .with_cell("y2", 2.0)
            .with_cell("y3", 3.0),
    ];

    let mut grid_aligned_spacer = TableSpec::new("GridAlignedSpacer", "Grid Aligned Spacer");
    grid_aligned_spacer.columns = vec![
        ColumnSpec::descriptor("item", "Item"),
        ColumnSpec::gutter(),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
    ];
    grid_aligned_spacer.rows = vec![
        RowSpec::new("r1")
            .with_cell("item", "Forecast")
            .with_cell("y2", 2.0)
            .with_cell("y3", 3.0),
    ];

    let manifest = ProjectManifest {
        model_name: "MisalignModel".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![
            SheetSpec {
                name: "AutoSheet".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: vec![
                    BandSpec {
                        gap: None,
                        lane_gap: Some(1),
                        page_break_before: false,
                        lanes: vec![
                            LaneSpec {
                                table_gap: None,
                                tables: vec![
                                    TableId::from("AutoRef"),
                                    TableId::from("AutoSameLaneMis"),
                                ],
                            },
                            LaneSpec {
                                table_gap: None,
                                tables: vec![TableId::from("AutoSideLane")],
                            },
                        ],
                    },
                    BandSpec {
                        gap: None,
                        lane_gap: None,
                        page_break_before: false,
                        lanes: vec![LaneSpec {
                            table_gap: None,
                            tables: vec![
                                TableId::from("AutoCrossBandMis"),
                                TableId::from("AutoAligned"),
                                TableId::from("AutoOneShared"),
                            ],
                        }],
                    },
                ],
            },
            SheetSpec {
                name: "GridSheet".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Grid {
                    col_width: Some(12.0),
                },
                print: None,
                bands: vec![
                    BandSpec {
                        gap: None,
                        lane_gap: None,
                        page_break_before: false,
                        lanes: vec![LaneSpec {
                            table_gap: None,
                            tables: vec![
                                TableId::from("GridRef"),
                                TableId::from("GridSameLaneMis"),
                            ],
                        }],
                    },
                    BandSpec {
                        gap: None,
                        lane_gap: None,
                        page_break_before: false,
                        lanes: vec![LaneSpec {
                            table_gap: None,
                            tables: vec![
                                TableId::from("GridCrossBandMis"),
                                TableId::from("GridAlignedSpacer"),
                            ],
                        }],
                    },
                ],
            },
        ],
    };

    let compiled = Compiler::compile(
        &manifest,
        &[
            auto_ref,
            auto_same_lane_mis,
            auto_side_lane,
            auto_cross_band_mis,
            auto_aligned,
            auto_one_shared,
            grid_ref,
            grid_same_lane_mis,
            grid_cross_band_mis,
            grid_aligned_spacer,
        ],
    )
    .unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::StackedColumnMisalignment]),
            ..Default::default()
        })
        .unwrap();

    let flagged_tables: Vec<String> = diags
        .iter()
        .map(|d| d.table.as_ref().unwrap().to_string())
        .collect();
    assert_eq!(
        flagged_tables,
        vec![
            "AutoSameLaneMis",
            "AutoCrossBandMis",
            "GridSameLaneMis",
            "GridCrossBandMis",
        ]
    );
    for d in &diags {
        assert_eq!(d.severity, DiagnosticSeverity::Warning);
        assert_eq!(d.coordinate, None);
    }
    assert!(diags[0].message.contains("AutoRef"));
    assert!(diags[0].message.contains("y2 (C != D)"));
    assert!(diags[0].message.contains("y3 (D != E)"));
    assert!(diags[2].message.contains("GridRef"));
    assert!(diags[2].message.contains("y2 (C != D)"));

    let report = compiled.check(&CheckOptions::default()).unwrap();
    let item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::StackedColumnMisalignment)
        .unwrap();
    assert_eq!(item.count, 4);
    assert_eq!(
        item.affected_targets,
        vec![
            "AutoSameLaneMis",
            "AutoCrossBandMis",
            "GridSameLaneMis",
            "GridCrossBandMis",
        ]
    );
    assert_eq!(
        item.next_action,
        NextAction::Layout {
            sheets: vec![SheetId::from("AutoSheet"), SheetId::from("GridSheet")],
        }
    );
}

#[test]
fn test_inc3_scenario_1_subtotal_double_count_positive_detection() {
    // Vertical cases on table "V":
    // r1 = 10, r2 = 20, r3 = 30, other = 5
    // sub_sum = SUM(V["r1".."r2", @col])
    // sub_add (Subtotal styled) = V["r1", @col] + V["r2", @col]
    // sub_nested = V["sub_sum", @col] + V["r3", @col]
    // bad_a (direct slice): SUM(V["r1".."sub_sum", @col]) -> includes r1, r2, sub_sum
    // bad_b (partial styled): SUM(V["r2", @col], V["sub_add", @col])
    // bad_c (transitive): SUM(V["r1".."r2", @col], V["sub_nested", @col])
    // bad_e1 (explicit + chain): V["r1", @col] + V["r2", @col] + V["sub_sum", @col]
    // bad_e2 (mixed +- chain): V["r1", @col] + V["r2", @col] - V["other", @col] + V["sub_sum", @col]
    // bad_e3 (RHS of Sub): V["other", @col] - (V["r1", @col] + V["r2", @col] + V["sub_sum", @col])
    let mut v_tbl = TableSpec::new("V", "Vertical Double Count");
    v_tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    v_tbl.rows = vec![
        RowSpec::new("r1").with_cell("c1", 10.0),
        RowSpec::new("r2").with_cell("c1", 20.0),
        RowSpec::new("sub_sum").with_expr(r#"SUM(V["r1".."r2", @col])"#),
        RowSpec::new("r3").with_cell("c1", 30.0),
        RowSpec::new("other").with_cell("c1", 5.0),
        RowSpec::new("sub_add")
            .with_style(Some(SemanticStyle::Subtotal))
            .with_expr(r#"V["r1", @col] + V["r2", @col]"#),
        RowSpec::new("sub_nested").with_expr(r#"V["sub_sum", @col] + V["r3", @col]"#),
        RowSpec::new("bad_a").with_expr(r#"SUM(V["r1".."sub_sum", @col])"#),
        RowSpec::new("bad_b").with_expr(r#"SUM(V["r2", @col], V["sub_add", @col])"#),
        RowSpec::new("bad_c").with_expr(r#"SUM(V["r1".."r2", @col], V["sub_nested", @col])"#),
        RowSpec::new("bad_e1").with_expr(r#"V["r1", @col] + V["r2", @col] + V["sub_sum", @col]"#),
        RowSpec::new("bad_e2")
            .with_expr(r#"V["r1", @col] + V["r2", @col] - V["other", @col] + V["sub_sum", @col]"#),
        RowSpec::new("bad_e3")
            .with_expr(r#"V["r1", @col] - V["other", @col] + V["r2", @col] + V["sub_sum", @col]"#),
        RowSpec::new("bad_e4").with_expr(
            r#"V["other", @col] - (V["r1", @col] + V["r2", @col] + V["sub_sum", @col])"#,
        ),
        RowSpec::new("bad_e5")
            .with_expr(r#"(V["r1", @col] + V["r2", @col] + V["sub_sum", @col]) / 2"#),
        RowSpec::new("bad_e6")
            .with_expr(r#"0.5 * (V["r1", @col] + V["r2", @col] + V["sub_sum", @col])"#),
    ];

    // Horizontal case (d) on table "H":
    // y1, y2, y3, fy_sum = SUM(H[@row, "y1".."y3"]), grand = SUM(H[@row, "y1".."fy_sum"])
    let mut h_tbl = TableSpec::new("H", "Horizontal Double Count");
    h_tbl.columns = vec![
        ColumnSpec::new("y1").with_header("Y1"),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
        ColumnSpec::new("fy_sum")
            .with_header("FY")
            .with_expr(r#"SUM(H[@row, "y1".."y3"])"#),
        ColumnSpec::new("grand")
            .with_header("Grand")
            .with_expr(r#"SUM(H[@row, "y1".."fy_sum"])"#),
    ];
    h_tbl.rows = vec![
        RowSpec::new("rev")
            .with_cell("y1", 10.0)
            .with_cell("y2", 20.0)
            .with_cell("y3", 30.0),
    ];

    let manifest = simple_manifest("DoubleCountPos", "Main", &["V", "H"]);
    let compiled = Compiler::compile(&manifest, &[v_tbl, h_tbl]).unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::SubtotalDoubleCount]),
            ..Default::default()
        })
        .unwrap();

    let coords: Vec<CellId> = diags
        .iter()
        .map(|d| d.coordinate.clone().unwrap())
        .collect();
    assert_eq!(
        coords,
        vec![
            CellId::new("V", "bad_a", "c1"),
            CellId::new("V", "bad_b", "c1"),
            CellId::new("V", "bad_c", "c1"),
            CellId::new("V", "bad_e1", "c1"),
            CellId::new("V", "bad_e2", "c1"),
            CellId::new("V", "bad_e3", "c1"),
            CellId::new("V", "bad_e4", "c1"),
            CellId::new("V", "bad_e5", "c1"),
            CellId::new("V", "bad_e6", "c1"),
            CellId::new("H", "rev", "grand"),
        ]
    );
    for d in &diags {
        assert_eq!(d.code, DiagnosticCode::SubtotalDoubleCount);
        assert_eq!(d.severity, DiagnosticSeverity::Warning);
        assert!(d.physical_address.as_deref().is_some_and(|a| !a.is_empty()));
    }

    let report = compiled.check(&CheckOptions::default()).unwrap();
    let item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::SubtotalDoubleCount)
        .unwrap();
    assert_eq!(item.count, 10);
    assert_eq!(item.severity, DiagnosticSeverity::Warning);
    assert_eq!(
        item.next_action,
        NextAction::Diagnostics {
            codes: vec![DiagnosticCode::SubtotalDoubleCount],
            severity: None,
            roots_only: false,
            sheets: Vec::new(),
            tables: Vec::new(),
        }
    );
}

#[test]
fn test_inc3_scenario_2_subtotal_double_count_zero_false_positives_and_dag_scalability() {
    // (a) Cash Flow / EBITDA accounting addbacks (SUM and +)
    let mut addback = TableSpec::new("Addback", "Accounting Addbacks");
    addback.columns = vec![ColumnSpec::new("v").with_header("V")];
    addback.rows = vec![
        RowSpec::new("ebitda").with_cell("v", 100.0),
        RowSpec::new("da").with_cell("v", 10.0),
        RowSpec::new("interest").with_cell("v", 5.0),
        RowSpec::new("tax").with_cell("v", 20.0),
        RowSpec::new("net_income")
            .with_style(Some(SemanticStyle::Subtotal))
            .with_expr(r#"(Addback["ebitda", @col] - Addback["da", @col] - Addback["interest", @col]) - Addback["tax", @col]"#),
        RowSpec::new("cf_sum").with_expr(r#"SUM(Addback["net_income", @col], Addback["tax", @col], Addback["interest", @col], Addback["da", @col])"#),
        RowSpec::new("cf_plus").with_expr(r#"Addback["net_income", @col] + Addback["tax", @col] + Addback["interest", @col] + Addback["da", @col]"#),
    ];

    // (b-i & b-ii) Direct horizontal roll-forward (Total styled) & 1-hop corkscrew roll-forward
    let mut roll_h = TableSpec::new("RollH", "Horizontal Roll-Forwards");
    roll_h.columns = vec![
        ColumnSpec::new("y1").with_header("Y1"),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
        ColumnSpec::new("y4").with_header("Y4"),
        ColumnSpec::new("y5").with_header("Y5"),
        ColumnSpec::new("total").with_header("Total"),
    ];
    let sum_y1_y5 = r#"SUM(RollH[@row, "y1".."y5"])"#;
    roll_h.rows = vec![
        RowSpec::new("esc")
            .with_cell("y1", 0.0)
            .with_cell("y2", 2.0)
            .with_cell("y3", 2.0)
            .with_cell("y4", 2.0)
            .with_cell("y5", 2.0)
            .with_cell("total", CellInput::formula(sum_y1_y5)),
        RowSpec::new("rent")
            .with_style(Some(SemanticStyle::Total))
            .with_cell("y1", 100.0)
            .with_cell("total", CellInput::formula(sum_y1_y5))
            .with_expr(r#"RollH["rent", col.prev] + RollH["esc", @col]"#),
        RowSpec::new("new_add")
            .with_cell("y1", 10.0)
            .with_cell("y2", 12.0)
            .with_cell("y3", 14.0)
            .with_cell("y4", 16.0)
            .with_cell("y5", 18.0)
            .with_cell("total", CellInput::formula(sum_y1_y5)),
        RowSpec::new("begin")
            .with_cell("y1", 50.0)
            .with_cell("total", CellInput::formula(sum_y1_y5))
            .with_expr(r#"RollH["end", col.prev]"#),
        RowSpec::new("end")
            .with_style(Some(SemanticStyle::Total))
            .with_cell("total", CellInput::formula(sum_y1_y5))
            .with_expr(r#"SUM(RollH["begin", @col], RollH["new_add", @col])"#),
        // Mid-period corkscrew average balances: (begin + end) / 2, 0.5 * (begin + end) * rate, (begin + end) * 0.5
        RowSpec::new("avg_div2")
            .with_cell("total", 0.0)
            .with_expr(r#"(RollH["begin", @col] + RollH["end", @col]) / 2"#),
        RowSpec::new("interest_half_left")
            .with_cell("total", 0.0)
            .with_expr(r#"0.5 * (RollH["begin", @col] + RollH["end", @col]) * 0.05"#),
        RowSpec::new("avg_half_right")
            .with_cell("total", 0.0)
            .with_expr(r#"(RollH["begin", @col] + RollH["end", @col]) * 0.5"#),
        // (c) Carry-forward inside SUM: both explicit-key `flat[y2] = flat[y1]` and `col.prev`
        RowSpec::new("flat")
            .with_cell("y1", 42.0)
            .with_cell("y2", CellInput::formula(r#"RollH["flat", "y1"]"#))
            .with_cell("total", CellInput::formula(sum_y1_y5))
            .with_expr(r#"RollH["flat", col.prev]"#),
    ];

    // (b-iv) Cross-table 3-statement cash corkscrew (CF["begin_cash", @col] = BS["cash", col.prev])
    let mut cf_x = TableSpec::new("CFX", "Cross-Table Cash Flow");
    cf_x.columns = vec![
        ColumnSpec::new("y1").with_header("Y1"),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
        ColumnSpec::new("total").with_header("Total"),
    ];
    cf_x.rows = vec![
        RowSpec::new("net_cf")
            .with_cell("y1", 10.0)
            .with_cell("y2", 15.0)
            .with_cell("y3", 20.0)
            .with_cell("total", CellInput::formula(r#"SUM(CFX[@row, "y1".."y3"])"#)),
        RowSpec::new("begin_cash")
            .with_cell("y1", 50.0)
            .with_cell("total", 0.0)
            .with_expr(r#"BSX["cash", col.prev]"#),
        RowSpec::new("end_cash")
            .with_style(Some(SemanticStyle::Total))
            .with_cell("total", CellInput::formula(r#"SUM(CFX[@row, "y1".."y3"])"#))
            .with_expr(r#"SUM(CFX["begin_cash", @col], CFX["net_cf", @col])"#),
    ];

    let mut bs_x = TableSpec::new("BSX", "Cross-Table Balance Sheet");
    bs_x.columns = vec![
        ColumnSpec::new("y1").with_header("Y1"),
        ColumnSpec::new("y2").with_header("Y2"),
        ColumnSpec::new("y3").with_header("Y3"),
    ];
    bs_x.rows = vec![
        RowSpec::new("cash")
            .with_style(Some(SemanticStyle::Total))
            .with_expr(r#"CFX["end_cash", @col]"#),
        RowSpec::new("avg_cash")
            .with_cell("y1", 50.0)
            .with_expr(r#"(BSX["cash", col.prev] + BSX["cash", @col]) / 2"#),
    ];

    // (b-iii) Vertical period roll-forward with Total column style
    let mut roll_v = TableSpec::new("RollV", "Vertical Roll-Forward");
    roll_v.columns = vec![
        ColumnSpec::new("esc").with_header("Esc"),
        ColumnSpec::new("rent")
            .with_header("Rent")
            .with_style(Some(SemanticStyle::Total))
            .with_expr(r#"RollV[row.prev, "rent"] + RollV[@row, "esc"]"#),
    ];
    roll_v.rows = vec![
        RowSpec::new("m1")
            .with_cell("esc", 0.0)
            .with_cell("rent", 100.0),
        RowSpec::new("m2").with_cell("esc", 5.0),
        RowSpec::new("m3").with_cell("esc", 5.0),
        RowSpec::new("m4").with_cell("esc", 5.0),
        RowSpec::new("m5").with_cell("esc", 5.0),
        RowSpec::new("tot")
            .with_style(Some(SemanticStyle::Total))
            .with_cell(
                "esc",
                CellInput::formula(r#"SUM(RollV["m1".."m5", "esc"])"#),
            )
            .with_cell(
                "rent",
                CellInput::formula(r#"SUM(RollV["m1".."m5", "rent"])"#),
            ),
    ];

    // (c) Single-cell copy, (d) multiplicative derivation, (e) negated adjustment
    let mut guards = TableSpec::new("Guards", "Guards");
    guards.columns = vec![ColumnSpec::new("v").with_header("V")];
    guards.rows = vec![
        RowSpec::new("r1").with_cell("v", 100.0),
        RowSpec::new("r2").with_cell("v", 50.0),
        RowSpec::new("copy").with_expr(r#"Guards["r1", @col]"#),
        RowSpec::new("sum_copy").with_expr(r#"SUM(Guards["r1", @col], Guards["copy", @col])"#),
        RowSpec::new("salary").with_cell("v", 200.0),
        RowSpec::new("bonus").with_expr(r#"Guards["salary", @col] * 0.2"#),
        RowSpec::new("total_comp")
            .with_expr(r#"SUM(Guards["salary", @col], Guards["bonus", @col])"#),
        RowSpec::new("sub_sum").with_expr(r#"SUM(Guards["r1".."r2", @col])"#),
        RowSpec::new("neg_sum")
            .with_expr(r#"SUM(Guards["r1".."r2", @col], -Guards["sub_sum", @col])"#),
        RowSpec::new("neg_chain")
            .with_expr(r#"Guards["r1", @col] + Guards["r2", @col] - Guards["sub_sum", @col]"#),
    ];

    // (f) 40-row Fibonacci-style pure-linear diamond DAG evaluated via SUM(f[1], f[40])
    // Uses explicit row keys (non-temporal!) to exercise full 38-layer memoized expansion.
    let mut fib = TableSpec::new("Fib", "Fibonacci Diamond DAG");
    fib.columns = vec![ColumnSpec::new("v").with_header("V")];
    let mut fib_rows = vec![
        RowSpec::new("f1").with_cell("v", 1.0),
        RowSpec::new("f2").with_cell("v", 1.0),
    ];
    for i in 3..=40 {
        fib_rows.push(RowSpec::new(format!("f{i}")).with_expr(format!(
            r#"Fib["f{}", @col] + Fib["f{}", @col]"#,
            i - 1,
            i - 2
        )));
    }
    fib_rows.push(RowSpec::new("check_fib").with_expr(r#"SUM(Fib["f1", @col], Fib["f40", @col])"#));
    fib.rows = fib_rows;

    // Also stress i64 coefficient overflow saturation (96-layer Fibonacci overflows i64) without panicking.
    let mut fib_ovf = TableSpec::new("FibOvf", "Fibonacci Overflow DAG");
    fib_ovf.columns = vec![ColumnSpec::new("v").with_header("V")];
    let mut ovf_rows = vec![
        RowSpec::new("f1").with_cell("v", 1.0),
        RowSpec::new("f2").with_cell("v", 1.0),
    ];
    for i in 3..=96 {
        ovf_rows.push(RowSpec::new(format!("f{i}")).with_expr(format!(
            r#"FibOvf["f{}", @col] + FibOvf["f{}", @col]"#,
            i - 1,
            i - 2
        )));
    }
    ovf_rows.push(
        RowSpec::new("check_ovf").with_expr(r#"SUM(FibOvf["f1", @col], FibOvf["f96", @col])"#),
    );
    fib_ovf.rows = ovf_rows;

    let manifest = simple_manifest(
        "DoubleCountNeg",
        "Main",
        &[
            "Addback", "RollH", "CFX", "BSX", "RollV", "Guards", "Fib", "FibOvf",
        ],
    );
    let compiled = Compiler::compile(
        &manifest,
        &[addback, roll_h, cf_x, bs_x, roll_v, guards, fib, fib_ovf],
    )
    .unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::SubtotalDoubleCount]),
            ..Default::default()
        })
        .unwrap();
    assert!(
        diags.is_empty(),
        "Expected 0 SUBTOTAL_DOUBLE_COUNT diagnostics, got: {diags:?}"
    );
}

#[test]
fn test_inc3_scenario_3_iferror_zero_in_distribution_and_guards() {
    let mut tbl = TableSpec::new("Dist", "Distribution Traps");
    tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    tbl.rows = vec![
        RowSpec::new("a").with_cell("v", 10.0),
        RowSpec::new("b").with_cell("v", 2.0),
        RowSpec::new("c").with_cell("v", 5.0),
        RowSpec::new("clean1").with_cell("v", 1.0),
        RowSpec::new("clean2").with_cell("v", 3.0),
        RowSpec::new("k").with_cell("v", 0.5),
        RowSpec::new("ebt").with_cell("v", 100.0),
        RowSpec::new("tax_rate").with_cell("v", 0.25),
        // Zero-on-error trap source cells:
        RowSpec::new("trap_iferror")
            .with_expr(r#"IFERROR(Dist["a", @col] / Dist["b", @col], 0)"#),
        RowSpec::new("trap_round")
            .with_expr(r#"ROUND(IFERROR(Dist["a", @col] / Dist["b", @col], 0), 1)"#),
        RowSpec::new("trap_neg_rounddown")
            .with_expr(r#"-ROUNDDOWN(IFERROR(Dist["a", @col] / Dist["b", @col], -0.0), 0)"#),
        RowSpec::new("trap_nested_iferror")
            .with_expr(r#"IFERROR(Dist["a", @col] / Dist["b", @col], IFERROR(Dist["c", @col] / Dist["b", @col], 0))"#),
        RowSpec::new("trap_iserror")
            .with_expr(r#"IF(ISERROR(Dist["a", @col] / Dist["b", @col]), 0, Dist["a", @col] / Dist["b", @col])"#),
        RowSpec::new("trap_not_iserror")
            .with_expr(r#"IF(NOT(ISERROR(Dist["a", @col] / Dist["b", @col])), Dist["a", @col] / Dist["b", @col], 0)"#),
        RowSpec::new("trap_alias_1").with_expr(r#"Dist["trap_iferror", @col]"#),
        RowSpec::new("trap_alias_2").with_expr(r#"Dist["trap_alias_1", @col]"#),
        // Non-trap formula cells (negative controls):
        RowSpec::new("tax_if").with_expr(r#"IF(Dist["ebt", @col] > 0, Dist["ebt", @col] * Dist["tax_rate", @col], 0)"#),
        RowSpec::new("shifted_trap").with_expr(r#"IFERROR(Dist["a", @col] / Dist["b", @col], 0) + Dist["c", @col]"#),
        // (a) Positive cases (must each emit 1 IFERROR_ZERO_IN_DISTRIBUTION warning):
        RowSpec::new("pos_avg_iferror").with_expr(r#"AVERAGE(Dist["clean1", @col], Dist["trap_iferror", @col])"#),
        RowSpec::new("pos_med_round").with_expr(r#"MEDIAN(Dist["clean1", @col], Dist["trap_round", @col])"#),
        RowSpec::new("pos_stdev_iserror").with_expr(r#"STDEV.S(Dist["clean1", @col], Dist["trap_iserror", @col])"#),
        RowSpec::new("pos_pct_not_iserror").with_expr(r#"PERCENTILE.INC(Dist["trap_iferror".."trap_not_iserror", @col], 0.5)"#),
        RowSpec::new("pos_min_slice").with_expr(r#"MIN(Dist["trap_iferror".."trap_round", @col])"#),
        RowSpec::new("pos_min_3arg").with_expr(r#"MIN(Dist["clean1", @col], Dist["clean2", @col], Dist["trap_iferror", @col])"#),
        RowSpec::new("pos_avg_alias").with_expr(r#"AVERAGE(Dist["clean1", @col], Dist["trap_alias_2", @col])"#),
        RowSpec::new("pos_avg_inline").with_expr(r#"AVERAGE(Dist["clean1", @col], IFERROR(Dist["a", @col] / Dist["b", @col], 0))"#),
        RowSpec::new("pos_avg_neg_rounddown").with_expr(r#"AVERAGE(Dist["clean1", @col], Dist["trap_neg_rounddown", @col])"#),
        RowSpec::new("pos_avg_nested").with_expr(r#"AVERAGE(Dist["clean1", @col], Dist["trap_nested_iferror", @col])"#),
        // (b) Negative controls (must each emit 0 diagnostics):
        RowSpec::new("neg_min_clamp").with_expr(r#"MIN(1.0, Dist["trap_iferror", @col])"#),
        RowSpec::new("neg_sum_slice").with_expr(r#"SUM(Dist["trap_iferror".."trap_not_iserror", @col])"#),
        RowSpec::new("neg_pct_k").with_expr(r#"PERCENTILE.INC(Dist["clean1".."clean2", @col], IFERROR(Dist["k", @col], 0))"#),
        RowSpec::new("neg_avg_if").with_expr(r#"AVERAGE(Dist["clean1", @col], Dist["tax_if", @col])"#),
        RowSpec::new("neg_avg_inline_if").with_expr(r#"AVERAGE(Dist["clean1", @col], IF(Dist["ebt", @col] > 0, Dist["ebt", @col] * Dist["tax_rate", @col], 0))"#),
        RowSpec::new("neg_avg_shifted").with_expr(r#"AVERAGE(Dist["clean1", @col], Dist["shifted_trap", @col])"#),
        RowSpec::new("neg_avg_inline_shifted").with_expr(r#"AVERAGE(Dist["clean1", @col], IFERROR(Dist["a", @col] / Dist["b", @col], 0) + Dist["c", @col])"#),
    ];

    let compiled =
        Compiler::compile(&simple_manifest("DistModel", "Main", &["Dist"]), &[tbl]).unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::IferrorZeroInDistribution]),
            ..Default::default()
        })
        .unwrap();
    let coords: Vec<CellId> = diags
        .iter()
        .map(|d| d.coordinate.clone().unwrap())
        .collect();
    assert_eq!(
        coords,
        vec![
            CellId::new("Dist", "pos_avg_iferror", "v"),
            CellId::new("Dist", "pos_med_round", "v"),
            CellId::new("Dist", "pos_stdev_iserror", "v"),
            CellId::new("Dist", "pos_pct_not_iserror", "v"),
            CellId::new("Dist", "pos_min_slice", "v"),
            CellId::new("Dist", "pos_min_3arg", "v"),
            CellId::new("Dist", "pos_avg_alias", "v"),
            CellId::new("Dist", "pos_avg_inline", "v"),
            CellId::new("Dist", "pos_avg_neg_rounddown", "v"),
            CellId::new("Dist", "pos_avg_nested", "v"),
        ]
    );
    for d in &diags {
        assert_eq!(d.code, DiagnosticCode::IferrorZeroInDistribution);
        assert_eq!(d.severity, DiagnosticSeverity::Warning);
        assert!(d.physical_address.as_deref().is_some_and(|a| !a.is_empty()));
    }

    let report = compiled.check(&CheckOptions::default()).unwrap();
    let item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::IferrorZeroInDistribution)
        .unwrap();
    assert_eq!(item.count, 10);
    assert_eq!(item.affected_targets.len(), 5);
    assert_eq!(item.truncated_count, 5);
    assert_eq!(
        item.next_action,
        NextAction::Diagnostics {
            codes: vec![DiagnosticCode::IferrorZeroInDistribution],
            severity: None,
            roots_only: false,
            sheets: Vec::new(),
            tables: Vec::new(),
        }
    );
}

#[test]
fn test_inc3_scenario_6_dead_vector_expr_detection() {
    // Table 1 ("MainDead"):
    // (a) dead_row: row.expr overridden in every Measure col (m1, m2)
    // (c) dead_col: Measure col.expr overridden in every DataRowSpec (dead_row, live_row)
    // (d) dead_desc_col: Descriptor col.expr (never broadcasts into descriptor column)
    // (e) live_row & live_col: partially overridden, still apply to >= 1 cell -> 0 warnings
    let mut main_dead = TableSpec::new("MainDead", "Main Dead Vector");
    main_dead.columns = vec![
        ColumnSpec::descriptor("item", "Item").with_expr("1 + 1"),
        ColumnSpec::new("m1").with_header("M1"),
        ColumnSpec::new("m2").with_header("M2").with_expr("99"),
        ColumnSpec::new("m3").with_header("M3").with_expr("10"),
    ];
    // `live_row` inherits `m1` from `row.expr`; `live_col_row` inherits `m3` from `col.expr`;
    // `dead_row` overrides all measure columns and `m2` is overridden in every row.
    main_dead.rows = vec![
        RowSpec::new("dead_row")
            .with_expr("1 + 2")
            .with_cell("item", "Dead Row")
            .with_cell("m1", 1.0)
            .with_cell("m2", 2.0)
            .with_cell("m3", 3.0),
        RowSpec::new("live_row")
            .with_expr("5 + 5")
            .with_cell("item", "Live Row")
            .with_cell("m2", 20.0)
            .with_cell("m3", 30.0),
        RowSpec::new("live_col_row")
            .with_cell("item", "Uses M3 Col Expr")
            .with_cell("m1", 7.0)
            .with_cell("m2", 8.0),
    ];

    // Table 2 ("DescOnly"):
    // (b) row.expr on a descriptor-only table (0 Measure columns)
    let mut desc_only = TableSpec::new("DescOnly", "Descriptor Only");
    desc_only.columns = vec![ColumnSpec::descriptor("note", "Note")];
    desc_only.rows = vec![
        RowSpec::new("r1")
            .with_expr("1 + 1")
            .with_cell("note", "Text only"),
    ];

    let manifest = simple_manifest("DeadVecModel", "Main", &["MainDead", "DescOnly"]);
    let compiled = Compiler::compile(&manifest, &[main_dead, desc_only]).unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::DeadVectorExpr]),
            ..Default::default()
        })
        .unwrap();

    assert_eq!(diags.len(), 4);
    for d in &diags {
        assert_eq!(d.code, DiagnosticCode::DeadVectorExpr);
        assert_eq!(d.severity, DiagnosticSeverity::Warning);
        assert_eq!(d.coordinate, None);
    }
    // Deterministic declaration order: MainDead rows -> MainDead cols -> DescOnly rows
    assert_eq!(diags[0].table, Some(TableId::from("MainDead")));
    assert!(diags[0].message.contains("dead_row"));
    assert_eq!(diags[1].table, Some(TableId::from("MainDead")));
    assert!(diags[1].message.contains("item"));
    assert_eq!(diags[2].table, Some(TableId::from("MainDead")));
    assert!(diags[2].message.contains("m2"));
    assert_eq!(diags[3].table, Some(TableId::from("DescOnly")));
    assert!(diags[3].message.contains("r1"));

    let report = compiled.check(&CheckOptions::default()).unwrap();
    let item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::DeadVectorExpr)
        .unwrap();
    assert_eq!(item.count, 4);
    assert_eq!(item.affected_targets, vec!["MainDead", "DescOnly"]);
    assert_eq!(
        item.next_action,
        NextAction::Diagnostics {
            codes: vec![DiagnosticCode::DeadVectorExpr],
            severity: None,
            roots_only: false,
            sheets: Vec::new(),
            tables: Vec::new(),
        }
    );
}

#[test]
fn test_inc3_scenario_7_all_five_codes_recompute_strict_and_institutional_zero_hits() {
    // 1. Model triggering all 5 new diagnostic codes and zero runtime errors
    // Table 1 ("TopTbl"): wide descriptor at Col B, measures y1 (Col C), y2 (Col D);
    //   also has SUBTOTAL_DOUBLE_COUNT, IFERROR_ZERO_IN_DISTRIBUTION, DEAD_VECTOR_EXPR.
    let mut top = TableSpec::new("TopTbl", "Top Table");
    top.columns = vec![
        ColumnSpec::descriptor("item", "Line Item"),
        ColumnSpec::new("y1").with_header("Y1"),
        ColumnSpec::new("y2").with_header("Y2"),
    ];
    top.rows = vec![
        RowSpec::new("a")
            .with_cell("item", "Very Long Operating Line Item Description")
            .with_cell("y1", 10.0)
            .with_cell("y2", 20.0),
        RowSpec::new("b")
            .with_cell("item", "Second Component")
            .with_cell("y1", 30.0)
            .with_cell("y2", 40.0),
        RowSpec::new("sub")
            .with_style(Some(SemanticStyle::Subtotal))
            .with_cell("item", "Subtotal")
            .with_expr(r#"SUM(TopTbl["a".."b", @col])"#),
        RowSpec::new("bad_total")
            .with_cell("item", "Double Counted Total")
            .with_expr(r#"SUM(TopTbl["a".."sub", @col])"#),
        RowSpec::new("ratio")
            .with_cell("item", "Guarded Ratio")
            .with_expr(r#"IFERROR(TopTbl["a", @col] / TopTbl["b", @col], 0)"#),
        RowSpec::new("avg_ratio")
            .with_cell("item", "Average Ratio")
            .with_expr(r#"AVERAGE(TopTbl["ratio", "y1".."y2"])"#),
        RowSpec::new("dead_row")
            .with_expr("1 + 1")
            .with_cell("item", "Dead Row")
            .with_cell("y1", 1.0)
            .with_cell("y2", 2.0),
    ];

    // Table 2 ("BottomTbl"): stacked below TopTbl at Col B with measures y1 (Col B), y2 (Col C)
    // -> triggers BOTH AUTO_MIXED_COLUMN_ROLES (Col B: TopTbl.item desc + BottomTbl.y1 measure)
    //    AND STACKED_COLUMN_MISALIGNMENT (y1: B != C, y2: C != D)!
    let mut bottom = TableSpec::new("BottomTbl", "Bottom Table");
    bottom.columns = vec![
        ColumnSpec::new("y1").with_header("Y1"),
        ColumnSpec::new("y2").with_header("Y2"),
    ];
    bottom.rows = vec![RowSpec::new("r1").with_cell("y1", 5.0).with_cell("y2", 6.0)];

    let mut manifest = simple_manifest("AllFiveModel", "Main", &["TopTbl", "BottomTbl"]);
    manifest.sheets[0].show_gridlines = false;
    let compiled = Arc::new(Compiler::compile(&manifest, &[top, bottom]).unwrap());

    assert!(!compiled.has_errors());
    assert!(
        compiled
            .emit_workbook(&EmissionOptions {
                strict: true,
                ..Default::default()
            })
            .is_ok()
    );

    let report = compiled.check(&CheckOptions::default()).unwrap();
    assert_eq!(report.status, CheckStatus::Warnings);
    assert_eq!(report.error_count, 0);
    assert_eq!(report.root_error_count, 0);
    let item_codes: Vec<DiagnosticCode> = report.items.iter().map(|i| i.code).collect();
    assert_eq!(
        item_codes,
        vec![
            DiagnosticCode::AutoMixedColumnRoles,
            DiagnosticCode::StackedColumnMisalignment,
            DiagnosticCode::SubtotalDoubleCount,
            DiagnosticCode::IferrorZeroInDistribution,
            DiagnosticCode::DeadVectorExpr,
        ]
    );

    let summary = compiled.summary();
    assert_eq!(summary.error_count, 0);
    assert_eq!(summary.warning_count, report.warning_count);
    assert_eq!(summary.diagnostics_by_code.len(), 5);
    assert_eq!(
        summary.diagnostics_by_code[&DiagnosticCode::AutoMixedColumnRoles],
        1
    );
    assert_eq!(
        summary.diagnostics_by_code[&DiagnosticCode::StackedColumnMisalignment],
        1
    );
    assert_eq!(
        summary.diagnostics_by_code[&DiagnosticCode::SubtotalDoubleCount],
        2
    );
    assert_eq!(
        summary.diagnostics_by_code[&DiagnosticCode::IferrorZeroInDistribution],
        2
    );
    assert_eq!(
        summary.diagnostics_by_code[&DiagnosticCode::DeadVectorExpr],
        1
    );

    // Chained RecomputedModel mirrors all 5 warning codes identically
    let mut ov1 = IndexMap::new();
    ov1.insert(CellId::new("TopTbl", "a", "y1"), ValueLiteral::Number(99.0));
    let recomputed1 = compiled.recompute(&ov1).unwrap();
    let mut ov2 = IndexMap::new();
    ov2.insert(CellId::new("TopTbl", "b", "y2"), ValueLiteral::Number(88.0));
    let recomputed2 = recomputed1.recompute(&ov2).unwrap();

    assert!(!recomputed2.has_errors());
    assert_eq!(recomputed2.check(&CheckOptions::default()).unwrap(), report);
    assert_eq!(
        recomputed2
            .diagnostics(&DiagnosticFilter::default())
            .unwrap(),
        compiled.diagnostics(&DiagnosticFilter::default()).unwrap()
    );

    // Layout markdown renders only layout/print diagnostics (and hard runtime errors),
    // keeping formula/spec warnings out of the layout view (exact cross-stack parity string).
    let layout_md = compiled
        .to_markdown(&ModelMarkdownOptions {
            detail: ModelMarkdownDetail::Layout,
            ..Default::default()
        })
        .unwrap();
    let expected_layout_md = "\
# AllFiveModel
Sheets: 1 | Tables: 2 | Cells: 23 (8 inputs, 8 formulas, 7 descriptors, 0 empty) | Errors: 0 | Warnings: 7

## Diagnostics

- [warning] `AUTO_MIXED_COLUMN_ROLES` sheet `Main`: Column B mixes descriptor (TopTbl.item) and measure (BottomTbl.y1) roles, inflating width to 41.00 (measure-only 12.00)
- [warning] `STACKED_COLUMN_MISALIGNMENT` `BottomTbl` (sheet `Main`): Shared measure columns misaligned with stacked table 'TopTbl': y1 (B != C), y2 (C != D)

## Sheet: Main
Layout: auto | Bounds: B2:D17 (16r x 3c, w:65)
Columns: A:2, B:41, C..D:12

- Band 1 (R2:R11, 10r x cols B..D, w:65):
  - `TopTbl` [B2:D11] 10r x 3c (w:65) | hdr:R4 body:R5:R11 | cols: desc B(1c), measure C..D(2c)
- Band 2 (R14:R17, 4r x cols B..C, w:53, gap:2r, right_empty:D (1c, w:12)):
  - `BottomTbl` [B14:C17] 4r x 2c (w:53) | title->D (+1 empty) hdr:R16 body:R17 | cols: measure B..C(2c)
";
    assert_eq!(layout_md, expected_layout_md);

    // 2. Institutional fixture 0-hit regression checks (three_statement, lbo, trading_comps)
    let new_codes = vec![
        DiagnosticCode::AutoMixedColumnRoles,
        DiagnosticCode::StackedColumnMisalignment,
        DiagnosticCode::SubtotalDoubleCount,
        DiagnosticCode::IferrorZeroInDistribution,
        DiagnosticCode::DeadVectorExpr,
    ];
    let fixture_models = [
        (
            "three_statement",
            fixtures::three_statement::build_three_statement_model(),
        ),
        ("lbo", fixtures::lbo::build_lbo_model("base")),
        (
            "trading_comps",
            fixtures::trading_comps::build_trading_comps_model(),
        ),
    ];
    for (name, (fx_manifest, fx_tables)) in fixture_models {
        let fx_compiled = Compiler::compile(&fx_manifest, &fx_tables).unwrap();
        let hits = fx_compiled
            .diagnostics(&DiagnosticFilter {
                codes: Some(new_codes.clone()),
                ..Default::default()
            })
            .unwrap();
        assert!(
            hits.is_empty(),
            "Institutional fixture '{name}' had unexpected hits: {hits:?}"
        );
    }
}

#[test]
fn test_stacked_column_misalignment_overlap_floor_and_best_match() {
    let make_measure_table = |id: &str, desc_count: usize, col_ids: &[&str]| {
        let mut tbl = TableSpec::new(id, id);
        for d in 0..desc_count {
            tbl.columns
                .push(ColumnSpec::descriptor(format!("d{d}"), format!("D{d}")));
        }
        let mut row = RowSpec::new("r1");
        for d in 0..desc_count {
            row = row.with_cell(format!("d{d}"), "Label");
        }
        for (i, cid) in col_ids.iter().enumerate() {
            tbl.columns.push(ColumnSpec::new(*cid).with_header(*cid));
            row = row.with_cell(*cid, (i + 1) as f64);
        }
        tbl.rows = vec![row];
        tbl
    };

    // Sheet 1: Disparate schemas with < 50% Jaccard overlap (`shared / union < 0.5`) -> 0 warnings
    // - PeerComps (13 cols) vs Benchmarks (9 cols) sharing 2/20 (10%)
    // - EVBridge (16 cols) vs Summary (10 cols) sharing 3/23 (13%)
    // - Below-50% subset boundary: FiveBase (5 cols) vs TwoSubset (2 cols) sharing 2/5 (40%)
    // - Unalignable partial overlap: FourBase (4 cols) vs FourPartial (4 cols) sharing 2/6 (33%)
    // - Wide superset + aligned narrow siblings: WideTop (10 cols) -> Multiples1 (2 cols) -> Multiples2 (2 cols)
    //   sharing 2/10 (20%) with WideTop and 2/2 (100%) aligned with Multiples1 -> 0 warnings
    let peers = make_measure_table(
        "Peers",
        1,
        &[
            "mcap",
            "p1",
            "p2",
            "p3",
            "p4",
            "p5",
            "p6",
            "p7",
            "p8",
            "p9",
            "p10",
            "ev_ebitda",
            "ev_ebit",
        ],
    );
    let benchmarks = make_measure_table(
        "Benchmarks",
        1,
        &[
            "firms",
            "b1",
            "b2",
            "b3",
            "b4",
            "b5",
            "b6",
            "ev_ebitda",
            "ev_ebit",
        ],
    );
    let ev_bridge = make_measure_table(
        "EvBridge",
        1,
        &[
            "spot", "s1", "s2", "s3", "s4", "mcap_b", "d1", "d2", "d3", "d4", "d5", "d6", "d7",
            "ev_b", "k1", "k2",
        ],
    );
    let summary = make_measure_table(
        "Summary",
        1,
        &[
            "spot", "mcap_b", "ev_b", "x1", "x2", "x3", "x4", "x5", "x6", "x7",
        ],
    );
    let five_base = make_measure_table("FiveBase", 1, &["q1", "q2", "q3", "q4", "q5"]);
    let two_subset = make_measure_table("TwoSubset", 2, &["q1", "q2"]);
    let four_base = make_measure_table("FourBase", 1, &["a1", "a2", "a3", "a4"]);
    let four_partial = make_measure_table("FourPartial", 1, &["a3", "a4", "b1", "b2"]);
    let wide_top = make_measure_table(
        "WideTop",
        1,
        &["u1", "u2", "u3", "u4", "u5", "u6", "u7", "u8", "w1", "w2"],
    );
    let multiples_1 = make_measure_table("Multiples1", 1, &["w1", "w2"]);
    let multiples_2 = make_measure_table("Multiples2", 1, &["w1", "w2"]);

    // Sheet 2: Exact 50% Jaccard boundaries (2/4 equal-width and 2/4 subset), anti-shadowing
    // (highest Jaccard overlap wins), and page_break_before enforcement
    let partial_top = make_measure_table("PartialTop", 1, &["m1", "m2", "p3"]);
    // Shares 2/4 (exact 50% Jaccard) with PartialTop and aligned -> 0 warnings
    let sibling_top = make_measure_table("SiblingTop", 1, &["m1", "m2", "m3"]);
    // Shares 2/4 (exact 50% Jaccard) with PartialTop & SiblingTop, shifted -> ties go to earliest ('PartialTop')
    let exact_half_mis = make_measure_table("ExactHalfMis", 2, &["m1", "m2", "q3"]);
    // Shares 2/4 (50%) with PartialTop AND 3/3 (100%) with SiblingTop: must compare against SiblingTop!
    let sibling_shifted = make_measure_table("SiblingShifted", 2, &["m1", "m2", "m3"]);
    // Exact 50% Jaccard subset boundary (2/4): 2-col table shifted under 4-col anchor -> fires against FourAnchor
    let four_anchor = make_measure_table("FourAnchor", 1, &["k1", "k2", "k3", "k4"]);
    let half_subset_mis = make_measure_table("HalfSubsetMis", 2, &["k1", "k2"]);
    // Separated by page_break_before: must still flag misalignment against SiblingTop
    let page_break_mis = make_measure_table("PageBreakMis", 2, &["m1", "m2", "m3"]);

    let manifest = ProjectManifest {
        model_name: "StackedOverlapModel".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![
            SheetSpec {
                name: "Disparate".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Grid {
                    col_width: Some(10.0),
                },
                print: None,
                bands: vec![BandSpec {
                    gap: None,
                    lane_gap: None,
                    page_break_before: false,
                    lanes: vec![LaneSpec {
                        table_gap: None,
                        tables: vec![
                            TableId::from("Peers"),
                            TableId::from("Benchmarks"),
                            TableId::from("EvBridge"),
                            TableId::from("Summary"),
                            TableId::from("FiveBase"),
                            TableId::from("TwoSubset"),
                            TableId::from("FourBase"),
                            TableId::from("FourPartial"),
                            TableId::from("WideTop"),
                            TableId::from("Multiples1"),
                            TableId::from("Multiples2"),
                        ],
                    }],
                }],
            },
            SheetSpec {
                name: "OverlapAndShadow".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: Some(SheetPrintSpec {
                    paper_size: PaperSize::Letter,
                    orientation: PageOrientation::Landscape,
                    fit: PrintFitMode::FitWidth,
                    center_horizontally: true,
                    header: None,
                    footer: None,
                }),
                bands: vec![
                    BandSpec {
                        gap: None,
                        lane_gap: None,
                        page_break_before: false,
                        lanes: vec![LaneSpec {
                            table_gap: None,
                            tables: vec![
                                TableId::from("PartialTop"),
                                TableId::from("SiblingTop"),
                                TableId::from("ExactHalfMis"),
                                TableId::from("SiblingShifted"),
                                TableId::from("FourAnchor"),
                                TableId::from("HalfSubsetMis"),
                            ],
                        }],
                    },
                    BandSpec {
                        gap: None,
                        lane_gap: None,
                        page_break_before: true,
                        lanes: vec![LaneSpec {
                            table_gap: None,
                            tables: vec![TableId::from("PageBreakMis")],
                        }],
                    },
                ],
            },
        ],
    };

    let compiled = Compiler::compile(
        &manifest,
        &[
            peers,
            benchmarks,
            ev_bridge,
            summary,
            five_base,
            two_subset,
            four_base,
            four_partial,
            wide_top,
            multiples_1,
            multiples_2,
            partial_top,
            sibling_top,
            exact_half_mis,
            sibling_shifted,
            four_anchor,
            half_subset_mis,
            page_break_mis,
        ],
    )
    .unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::StackedColumnMisalignment]),
            ..Default::default()
        })
        .unwrap();

    let flagged: Vec<(&str, &str)> = diags
        .iter()
        .map(|d| (d.table.as_ref().unwrap().as_str(), d.message.as_str()))
        .collect();
    assert_eq!(flagged.len(), 4, "unexpected diagnostics: {flagged:?}");
    // Exact 50% Jaccard boundary (2/4 with PartialTop and SiblingTop) ties to earliest ('PartialTop')
    assert_eq!(flagged[0].0, "ExactHalfMis");
    assert!(flagged[0].1.contains("'PartialTop'"));
    // Anti-shadowing: SiblingShifted qualifies against PartialTop (2/4 = 50%) AND SiblingTop (3/3 = 100%),
    // so it must report against the highest-overlap sibling ('SiblingTop') with all 3 columns.
    assert_eq!(flagged[1].0, "SiblingShifted");
    assert!(
        flagged[1].1.contains("'SiblingTop'")
            && flagged[1].1.contains("m1")
            && flagged[1].1.contains("m2")
            && flagged[1].1.contains("m3"),
        "expected highest-overlap SiblingTop match, got: {}",
        flagged[1].1
    );
    // Exact 50% Jaccard subset boundary (2/4) fires on HalfSubsetMis against FourAnchor
    assert_eq!(flagged[2].0, "HalfSubsetMis");
    assert!(flagged[2].1.contains("'FourAnchor'"));
    // page_break_before does not suppress genuine stacked misalignment
    assert_eq!(flagged[3].0, "PageBreakMis");
    assert!(flagged[3].1.contains("'SiblingTop'"));
}

#[test]
fn test_check_report_table_diversified_targets_singular_root_and_layout_filtering() {
    // 6 tables with 3 FORMULA_COMPLEXITY hits each (18 total) + 1 wide table triggering PRINT_LOW_SCALE
    let mut tables = Vec::new();
    let mut table_ids = Vec::new();
    let chain_21 = (1..=21)
        .map(|i| format!(r#"BaseVals["r{i}", "v"]"#))
        .collect::<Vec<_>>()
        .join(" + ");

    let mut base_vals = TableSpec::new("BaseVals", "Base Values");
    base_vals.columns = vec![ColumnSpec::new("v").with_header("V")];
    for i in 1..=21 {
        base_vals
            .rows
            .push(RowSpec::new(format!("r{i}")).with_cell("v", i as f64));
    }
    table_ids.push("BaseVals".to_string());
    tables.push(base_vals);

    for t in 1..=6 {
        let tid = format!("Sens{t}");
        let mut tbl = TableSpec::new(tid.as_str(), &tid);
        tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
        for r in 1..=3 {
            tbl.rows
                .push(RowSpec::new(format!("c{r}")).with_cell("v", CellInput::formula(&chain_21)));
        }
        table_ids.push(tid);
        tables.push(tbl);
    }

    // 2 tables with 4 VECTOR_LITERAL_OVERRIDE hits each (8 total) -> round-robin picks 3 from T1 + 2 from T2
    for t in 1..=2 {
        let tid = format!("VoTbl{t}");
        let mut tbl = TableSpec::new(tid.as_str(), &tid);
        tbl.columns = vec![
            ColumnSpec::new("m1").with_header("M1"),
            ColumnSpec::new("m2").with_header("M2"),
            ColumnSpec::new("m3").with_header("M3"),
        ];
        for r in 1..=4 {
            tbl.rows.push(
                RowSpec::new(format!("r{r}"))
                    .with_expr("10")
                    .with_cell("m2", 99.0),
            );
        }
        table_ids.push(tid);
        tables.push(tbl);
    }

    // Wide table triggering PRINT_LOW_SCALE on the same sheet
    let mut wide = TableSpec::new("WideTable", "Wide Table");
    let mut wide_row = RowSpec::new("r1");
    for c in 1..=25 {
        let cid = format!("c{c}");
        wide.columns
            .push(ColumnSpec::new(cid.as_str()).with_header(&cid));
        wide_row = wide_row.with_cell(cid, c as f64);
    }
    wide.rows = vec![wide_row];
    table_ids.push("WideTable".to_string());
    tables.push(wide);

    let mut manifest = ProjectManifest {
        model_name: "DiversifyModel".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![SheetSpec {
            name: "Main".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: true,
            layout: SheetLayoutSpec::Grid {
                col_width: Some(12.0),
            },
            print: Some(SheetPrintSpec {
                paper_size: PaperSize::Letter,
                orientation: PageOrientation::Landscape,
                fit: PrintFitMode::FitWidth,
                center_horizontally: true,
                header: None,
                footer: None,
            }),
            bands: vec![BandSpec {
                gap: None,
                lane_gap: None,
                page_break_before: false,
                lanes: vec![LaneSpec {
                    table_gap: None,
                    tables: table_ids
                        .iter()
                        .map(|s| TableId::from(s.as_str()))
                        .collect(),
                }],
            }],
        }],
    };
    let compiled = Compiler::compile(&manifest, &tables).unwrap();
    let report = compiled.check(&CheckOptions::default()).unwrap();

    // 6 tables x 3 FORMULA_COMPLEXITY -> 1 target from each of first 5 tables in canonical order
    let fc_item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::FormulaComplexity)
        .unwrap();
    assert_eq!(fc_item.count, 18);
    assert_eq!(fc_item.truncated_count, 13);
    assert_eq!(
        fc_item.affected_targets,
        vec![
            r#"Sens1["c1", "v"]"#,
            r#"Sens2["c1", "v"]"#,
            r#"Sens3["c1", "v"]"#,
            r#"Sens4["c1", "v"]"#,
            r#"Sens5["c1", "v"]"#,
        ]
    );

    // 2 tables x 4 VECTOR_LITERAL_OVERRIDE -> 3 from VoTbl1 + 2 from VoTbl2 in canonical order
    let vo_item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::VectorLiteralOverride)
        .unwrap();
    assert_eq!(vo_item.count, 8);
    assert_eq!(vo_item.truncated_count, 3);
    assert_eq!(
        vo_item.affected_targets,
        vec![
            r#"VoTbl1["r1", "m2"]"#,
            r#"VoTbl1["r2", "m2"]"#,
            r#"VoTbl1["r3", "m2"]"#,
            r#"VoTbl2["r1", "m2"]"#,
            r#"VoTbl2["r2", "m2"]"#,
        ]
    );

    // to_markdown("layout") renders PRINT_LOW_SCALE under ## Diagnostics, omitting all 18 FORMULA_COMPLEXITY
    // and 8 VECTOR_LITERAL_OVERRIDE warnings.
    let layout_md = compiled
        .to_markdown(&ModelMarkdownOptions {
            detail: ModelMarkdownDetail::Layout,
            sheets: Some(vec![SheetId::from("Main")]),
            ..Default::default()
        })
        .unwrap();
    assert!(layout_md.contains("## Diagnostics"));
    assert!(layout_md.contains("PRINT_LOW_SCALE"));
    assert!(!layout_md.contains("FORMULA_COMPLEXITY"));
    assert!(!layout_md.contains("VECTOR_LITERAL_OVERRIDE"));

    // Pluralization regression in CheckReport::to_markdown header: 1 root vs 2 roots
    let mut single_root_tbl = TableSpec::new("SingleRoot", "Single Root");
    single_root_tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    single_root_tbl.rows = vec![
        RowSpec::new("root1").with_cell("v", CellInput::formula("1 / 0")),
        RowSpec::new("prop1").with_cell("v", CellInput::formula(r#"SingleRoot["root1", "v"] + 1"#)),
        RowSpec::new("prop2").with_cell("v", CellInput::formula(r#"SingleRoot["prop1", "v"] + 1"#)),
    ];
    manifest.sheets = vec![SheetSpec {
        name: "ErrSheet".to_string(),
        tab_color: None,
        freeze_panes: None,
        show_gridlines: true,
        layout: SheetLayoutSpec::Auto,
        print: None,
        bands: vec![BandSpec {
            gap: None,
            lane_gap: None,
            page_break_before: false,
            lanes: vec![LaneSpec {
                table_gap: None,
                tables: vec![TableId::from("SingleRoot")],
            }],
        }],
    }];
    let single_root_model = Compiler::compile(&manifest, &[single_root_tbl]).unwrap();
    let single_md = single_root_model
        .check(&CheckOptions::default())
        .unwrap()
        .to_markdown(ActionSyntax::Rust);
    assert!(
        single_md.starts_with("Status: errors | Errors: 3 (1 root) | Warnings: 0\n"),
        "expected singular '(1 root)', got:\n{single_md}"
    );
    assert!(single_md.contains("`RUNTIME_ERROR` x3 (1 root):"));

    let mut two_root_tbl = TableSpec::new("TwoRoots", "Two Roots");
    two_root_tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    two_root_tbl.rows = vec![
        RowSpec::new("root1").with_cell("v", CellInput::formula("1 / 0")),
        RowSpec::new("root2").with_cell("v", CellInput::formula("LN(-1)")),
        RowSpec::new("prop1").with_cell("v", CellInput::formula(r#"TwoRoots["root1", "v"] + 1"#)),
        RowSpec::new("prop2").with_cell("v", CellInput::formula(r#"TwoRoots["root2", "v"] + 1"#)),
    ];
    manifest.sheets[0].bands[0].lanes[0].tables = vec![TableId::from("TwoRoots")];
    let two_root_model = Compiler::compile(&manifest, &[two_root_tbl]).unwrap();
    let two_md = two_root_model
        .check(&CheckOptions::default())
        .unwrap()
        .to_markdown(ActionSyntax::Rust);
    assert!(
        two_md.starts_with("Status: errors | Errors: 4 (2 roots) | Warnings: 0\n"),
        "expected plural '(2 roots)', got:\n{two_md}"
    );
}

#[test]
fn test_formula_complexity_includes_leading_equals_and_syntactic_refs_wording() {
    // Construct exact lowered UTF-16 lengths (including leading '='):
    // `=CHOOSE(1,"<a:242>","<b:241>")` -> 1 + 9 + 1 + 242 + 1 + 1 + 1 + 241 + 1 + 1 = 499; adjust directly.
    // `=CHOOSE(1,"` (11) + `","` (3) + `")` (2) = 16 UTF-16 code units.
    // Total = 16 + len(a) + len(b):
    //   - 500: a = 242, b = 242 -> 16 + 484 = 500 (at threshold -> clean)
    //   - 501: a = 243, b = 242 -> 16 + 485 = 501 (exceeds threshold -> flagged as 501)
    let mut tbl = TableSpec::new("FCExact", "FC Exact");
    tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    for i in 1..=21 {
        tbl.rows
            .push(RowSpec::new(format!("r{i}")).with_cell("v", i as f64));
    }
    let s242 = "a".repeat(242);
    let s243 = "a".repeat(243);
    tbl.rows.push(RowSpec::new("exact_500").with_cell(
        "v",
        CellInput::formula(format!(r#"CHOOSE(1, "{s242}", "{s242}")"#)),
    ));
    tbl.rows.push(RowSpec::new("exact_501").with_cell(
        "v",
        CellInput::formula(format!(r#"CHOOSE(1, "{s243}", "{s242}")"#)),
    ));
    let chain_21 = (1..=21)
        .map(|i| format!(r#"FCExact["r{i}", @col]"#))
        .collect::<Vec<_>>()
        .join(" + ");
    tbl.rows
        .push(RowSpec::new("refs_21").with_cell("v", CellInput::formula(&chain_21)));
    let refs_and_long = format!(r#"IF(({chain_21}) > 0, "{s243}", "{s242}")"#);
    tbl.rows
        .push(RowSpec::new("refs_and_long").with_cell("v", CellInput::formula(refs_and_long)));

    let manifest = simple_manifest("FCExactModel", "Main", &["FCExact"]);
    let compiled = Compiler::compile(&manifest, &[tbl]).unwrap();

    let f500 = compiled
        .inspect_cell(
            &TableId::from("FCExact"),
            &RowId::from("exact_500"),
            &ColId::from("v"),
        )
        .unwrap()
        .excel_formula
        .unwrap();
    let f501 = compiled
        .inspect_cell(
            &TableId::from("FCExact"),
            &RowId::from("exact_501"),
            &ColId::from("v"),
        )
        .unwrap()
        .excel_formula
        .unwrap();
    assert_eq!(f500.encode_utf16().count(), 500);
    assert_eq!(f501.encode_utf16().count(), 501);

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::FormulaComplexity]),
            ..Default::default()
        })
        .unwrap();
    let coords: Vec<CellId> = diags
        .iter()
        .map(|d| d.coordinate.clone().unwrap())
        .collect();
    assert_eq!(
        coords,
        vec![
            CellId::new("FCExact", "exact_501", "v"),
            CellId::new("FCExact", "refs_21", "v"),
            CellId::new("FCExact", "refs_and_long", "v"),
        ]
    );
    assert!(
        diags[0].message.contains("501 UTF-16 code units"),
        "expected 501 matching excel_formula.len(), got: {}",
        diags[0].message
    );
    assert!(
        diags[1].message.contains("21 syntactic references"),
        "expected 'syntactic references' wording, got: {}",
        diags[1].message
    );
    assert!(
        diags[2].message.contains("21 syntactic references")
            && diags[2].message.contains("lowered UTF-16 code units"),
        "expected combined wording, got: {}",
        diags[2].message
    );
}

#[test]
fn test_basis_points_rounded_zero_boundaries_decimals_and_noise() {
    let mut rates = TableSpec::new("Rates", "Rate Inputs");
    rates.columns = vec![
        ColumnSpec::descriptor("item", "Input"),
        ColumnSpec::new("v").with_header("Value"),
    ];
    rates.rows = vec![
        RowSpec::new("r_hi")
            .with_cell("item", "High rate")
            .with_cell("v", 0.055),
        RowSpec::new("r_lo")
            .with_cell("item", "Low rate")
            .with_cell("v", 0.0495),
        RowSpec::new("p1")
            .with_cell("item", "Point one")
            .with_cell("v", 0.1),
        RowSpec::new("p2")
            .with_cell("item", "Point two")
            .with_cell("v", 0.2),
        RowSpec::new("p3")
            .with_cell("item", "Point three")
            .with_cell("v", 0.3),
        RowSpec::new("bps_scale")
            .with_cell("item", "Bps scale")
            .with_cell("v", 10_000.0),
    ];

    let mut tbl = TableSpec::new("BpsAudit", "Basis Points Audit");
    tbl.columns = vec![
        ColumnSpec::descriptor("item", "Metric"),
        ColumnSpec::new("bps")
            .with_header("Spread")
            .with_format(Some(FormatPreset::BasisPoints)),
        ColumnSpec::new("pct")
            .with_header("Rate")
            .with_format(Some(FormatPreset::Percentage)),
    ];
    tbl.rows = vec![
        // Should warn at default decimals=0
        RowSpec::new("pos_dec")
            .with_cell("item", "Credit spread decimal")
            .with_cell("bps", 0.005506)
            .with_cell("pct", 0.005506),
        RowSpec::new("neg_dec")
            .with_cell("item", "Negative decimal")
            .with_cell("bps", -0.018)
            .with_cell("pct", -0.018),
        RowSpec::new("below_half_pos")
            .with_cell("item", "Below half +")
            .with_cell("bps", 0.4999)
            .with_cell("pct", 0.01),
        RowSpec::new("below_half_neg")
            .with_cell("item", "Below half -")
            .with_cell("bps", -0.4999)
            .with_cell("pct", 0.01),
        RowSpec::new("unscaled_formula")
            .with_cell("item", "Unscaled diff")
            .with_cell(
                "bps",
                CellInput::formula(r#"Rates["r_hi", "v"] - Rates["r_lo", "v"]"#),
            )
            .with_cell("pct", 0.0055),
        // Should NOT warn at decimals=0
        RowSpec::new("exact_half_pos")
            .with_cell("item", "Exact half +")
            .with_cell("bps", 0.5)
            .with_cell("pct", 0.01),
        RowSpec::new("exact_half_neg")
            .with_cell("item", "Exact half -")
            .with_cell("bps", -0.5)
            .with_cell("pct", 0.01),
        RowSpec::new("sig15_half")
            .with_cell("item", "15-sig-digit half")
            .with_cell("bps", 0.499_999_999_999_999_94)
            .with_cell("pct", 0.01),
        RowSpec::new("exact_zero")
            .with_cell("item", "Exact zero")
            .with_cell("bps", 0.0)
            .with_cell("pct", 0.0),
        RowSpec::new("fp_noise")
            .with_cell("item", "Float cancellation dust")
            .with_cell(
                "bps",
                CellInput::formula(
                    r#"(Rates["p1", "v"] + Rates["p2", "v"] - Rates["p3", "v"]) * Rates["bps_scale", "v"]"#,
                ),
            )
            .with_cell("pct", 0.0),
        RowSpec::new("eps_floor")
            .with_cell("item", "At eps floor")
            .with_cell("bps", 1e-9)
            .with_cell("pct", 0.0),
        RowSpec::new("scaled_formula")
            .with_cell("item", "Properly scaled")
            .with_cell(
                "bps",
                CellInput::formula(
                    r#"(Rates["r_hi", "v"] - Rates["r_lo", "v"]) * Rates["bps_scale", "v"]"#,
                ),
            )
            .with_cell("pct", 0.0055),
        RowSpec::new("empty_cell")
            .with_cell("item", "Empty")
            .with_cell("bps", CellInput::Literal(ValueLiteral::Null))
            .with_cell("pct", CellInput::Literal(ValueLiteral::Null)),
        // Explicit decimals=1
        RowSpec::new("dec1_warn_small")
            .with_decimals(Some(1))
            .with_cell("item", "Dec1 warn 0.005506")
            .with_cell("bps", 0.005506)
            .with_cell("pct", 0.005506),
        RowSpec::new("dec1_warn_edge")
            .with_decimals(Some(1))
            .with_cell("item", "Dec1 warn 0.0499")
            .with_cell("bps", 0.0499)
            .with_cell("pct", 0.01),
        RowSpec::new("dec1_clean_edge")
            .with_decimals(Some(1))
            .with_cell("item", "Dec1 clean 0.05")
            .with_cell("bps", 0.05)
            .with_cell("pct", 0.01),
        RowSpec::new("dec1_clean_quarter")
            .with_decimals(Some(1))
            .with_cell("item", "Dec1 clean 0.25")
            .with_cell("bps", 0.25)
            .with_cell("pct", 0.01),
        // Explicit decimals=2
        RowSpec::new("dec2_warn")
            .with_decimals(Some(2))
            .with_cell("item", "Dec2 warn 0.004")
            .with_cell("bps", 0.004)
            .with_cell("pct", 0.004),
        RowSpec::new("dec2_clean")
            .with_decimals(Some(2))
            .with_cell("item", "Dec2 clean 0.005506")
            .with_cell("bps", 0.005506)
            .with_cell("pct", 0.005506),
    ];

    let manifest = ProjectManifest {
        model_name: "BpsAuditModel".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![
            SheetSpec {
                name: "Assumptions".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("Rates")]),
            },
            SheetSpec {
                name: "Main".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("BpsAudit")]),
            },
        ],
    };
    let compiled = Compiler::compile(&manifest, &[rates, tbl]).unwrap();

    // Never an error: has_errors() is false and strict emission succeeds
    assert!(!compiled.has_errors());
    assert!(
        compiled
            .emit_workbook(&EmissionOptions {
                strict: true,
                ..Default::default()
            })
            .is_ok()
    );

    // 15-sig-digit boundary formats as "1 bps", matching diagnostic exclusion
    assert_eq!(
        compiled
            .cell_formatted(
                &TableId::from("BpsAudit"),
                &RowId::from("sig15_half"),
                &ColId::from("bps"),
            )
            .unwrap(),
        "1 bps"
    );

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::BasisPointsRoundedZero]),
            ..Default::default()
        })
        .unwrap();
    let coords: Vec<CellId> = diags
        .iter()
        .map(|d| d.coordinate.clone().unwrap())
        .collect();
    assert_eq!(
        coords,
        vec![
            CellId::new("BpsAudit", "pos_dec", "bps"),
            CellId::new("BpsAudit", "neg_dec", "bps"),
            CellId::new("BpsAudit", "below_half_pos", "bps"),
            CellId::new("BpsAudit", "below_half_neg", "bps"),
            CellId::new("BpsAudit", "unscaled_formula", "bps"),
            CellId::new("BpsAudit", "dec1_warn_small", "bps"),
            CellId::new("BpsAudit", "dec1_warn_edge", "bps"),
            CellId::new("BpsAudit", "dec2_warn", "bps"),
        ]
    );
    assert!(diags.iter().all(|d| {
        d.severity == DiagnosticSeverity::Warning
            && d.origin.is_none()
            && d.sheet == Some(SheetId::from("Main"))
            && d.table == Some(TableId::from("BpsAudit"))
            && d.physical_address.as_deref().is_some_and(|a| !a.is_empty())
    }));
    assert_eq!(
        diags[0].message,
        "Value 0.005506 rounds to \"0 bps\" under unscaled basis_points format (decimals=0); store basis points directly, increase decimals, or use format=\"percentage\""
    );
    assert_eq!(
        diags[5].message,
        "Value 0.005506 rounds to \"0.0 bps\" under unscaled basis_points format (decimals=1); store basis points directly, increase decimals, or use format=\"percentage\""
    );
    assert_eq!(
        diags[7].message,
        "Value 0.004 rounds to \"0.00 bps\" under unscaled basis_points format (decimals=2); store basis points directly, increase decimals, or use format=\"percentage\""
    );

    // CheckReport bounds targets at 5 with truncated_count = 3 and NextAction::Diagnostics
    let report = compiled.check(&CheckOptions::default()).unwrap();
    assert_eq!(report.status, CheckStatus::Warnings);
    assert_eq!(report.error_count, 0);
    assert_eq!(report.warning_count, 8);
    assert_eq!(report.items.len(), 1);
    let item = &report.items[0];
    assert_eq!(item.code, DiagnosticCode::BasisPointsRoundedZero);
    assert_eq!(item.severity, DiagnosticSeverity::Warning);
    assert_eq!(item.count, 8);
    assert_eq!(item.root_count, None);
    assert_eq!(item.affected_targets.len(), 5);
    assert_eq!(item.truncated_count, 3);
    assert_eq!(
        item.next_action,
        NextAction::Diagnostics {
            codes: vec![DiagnosticCode::BasisPointsRoundedZero],
            severity: None,
            roots_only: false,
            sheets: Vec::new(),
            tables: Vec::new(),
        }
    );

    let md_py = report.to_markdown(ActionSyntax::Python);
    assert!(md_py.contains("`BASIS_POINTS_ROUNDED_ZERO` x8:"));
    assert!(md_py.contains("(+3 more)"));
    assert!(md_py.contains(r#"model.diagnostics(codes=["BASIS_POINTS_ROUNDED_ZERO"])"#));

    let summary = compiled.summary();
    assert_eq!(summary.warning_count, 8);
    assert_eq!(
        summary
            .diagnostics_by_code
            .get(&DiagnosticCode::BasisPointsRoundedZero),
        Some(&8)
    );

    // Non-layout diagnostic: excluded from to_markdown("layout") ## Diagnostics
    assert!(!DiagnosticCode::BasisPointsRoundedZero.is_layout());
    let layout_md = compiled
        .to_markdown(&ModelMarkdownOptions {
            detail: ModelMarkdownDetail::Layout,
            ..Default::default()
        })
        .unwrap();
    assert!(layout_md.contains("Warnings: 8"));
    assert!(!layout_md.contains("BASIS_POINTS_ROUNDED_ZERO"));

    // Custom theme basis_points_decimals=1 is honored when cell decimals is None
    let mut theme = f8_core::model::Theme::corporate_navy();
    theme.number_formats.defaults.basis_points_decimals = 1;
    let mut theme_tbl = TableSpec::new("ThemeBps", "Theme Bps");
    theme_tbl.columns = vec![
        ColumnSpec::new("v")
            .with_header("Spread")
            .with_format(Some(FormatPreset::BasisPoints)),
    ];
    theme_tbl.rows = vec![
        RowSpec::new("ok").with_cell("v", 0.25),
        RowSpec::new("warn").with_cell("v", 0.01),
    ];
    let theme_manifest = ProjectManifest {
        model_name: "ThemeBpsModel".to_string(),
        theme: ThemeSpec::Custom(Box::new(theme)),
        sheets: vec![SheetSpec {
            name: "Main".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: true,
            layout: SheetLayoutSpec::Auto,
            print: None,
            bands: SheetSpec::stacked_bands([TableId::from("ThemeBps")]),
        }],
    };
    let theme_compiled = Compiler::compile(&theme_manifest, &[theme_tbl]).unwrap();
    let theme_diags = theme_compiled
        .diagnostics(&DiagnosticFilter::default())
        .unwrap();
    assert_eq!(theme_diags.len(), 1);
    assert_eq!(
        theme_diags[0].coordinate,
        Some(CellId::new("ThemeBps", "warn", "v"))
    );
    assert!(theme_diags[0].message.contains("decimals=1"));
    assert!(theme_diags[0].message.contains("\"0.0 bps\""));
}

#[test]
fn test_basis_points_rounded_zero_recompute_overlay_and_error_cells() {
    let mut tbl = TableSpec::new("Spreads", "Spreads");
    tbl.columns = vec![
        ColumnSpec::new("rate_a")
            .with_header("Rate A")
            .with_format(Some(FormatPreset::Percentage)),
        ColumnSpec::new("rate_b")
            .with_header("Rate B")
            .with_format(Some(FormatPreset::Percentage)),
        ColumnSpec::new("bps_diff")
            .with_header("Diff (bps)")
            .with_format(Some(FormatPreset::BasisPoints)),
    ];
    tbl.rows = vec![
        RowSpec::new("r1")
            .with_cell("rate_a", 0.055)
            .with_cell("rate_b", 0.0495)
            .with_cell(
                "bps_diff",
                CellInput::formula(r#"Spreads["r1", "rate_a"] - Spreads["r1", "rate_b"]"#),
            ),
        RowSpec::new("r2")
            .with_cell("rate_a", 0.0)
            .with_cell("rate_b", 0.0)
            .with_cell("bps_diff", 55.0),
        RowSpec::new("r_err")
            .with_cell("rate_a", 0.0)
            .with_cell("rate_b", 0.0)
            .with_cell("bps_diff", CellInput::formula("1 / 0")),
    ];

    let manifest = simple_manifest("RecomputeBps", "Main", &["Spreads"]);
    let compiled = Arc::new(Compiler::compile(&manifest, &[tbl]).unwrap());

    // Base model: r1.bps_diff = 0.0055 warns; r2.bps_diff = 55.0 is clean; r_err is RUNTIME_ERROR only
    let base_bps = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::BasisPointsRoundedZero]),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(base_bps.len(), 1);
    assert_eq!(
        base_bps[0].coordinate,
        Some(CellId::new("Spreads", "r1", "bps_diff"))
    );

    // Recompute: make r1 diff exact 0.0 (clears warning) and pin r2.bps_diff to 0.018 (adds warning)
    let mut overrides = IndexMap::new();
    overrides.insert(
        CellId::new("Spreads", "r1", "rate_a"),
        ValueLiteral::Number(0.0495),
    );
    overrides.insert(
        CellId::new("Spreads", "r2", "bps_diff"),
        ValueLiteral::Number(0.018),
    );
    let recomp = compiled.recompute(&overrides).unwrap();

    let recomp_bps = recomp
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::BasisPointsRoundedZero]),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(recomp_bps.len(), 1);
    assert_eq!(
        recomp_bps[0].coordinate,
        Some(CellId::new("Spreads", "r2", "bps_diff"))
    );

    // Pin r_err to 0.01 and r2 back to 55.0: runtime error clears, only r_err warns as bps-rounded-zero
    let mut overrides2 = IndexMap::new();
    overrides2.insert(
        CellId::new("Spreads", "r2", "bps_diff"),
        ValueLiteral::Number(55.0),
    );
    overrides2.insert(
        CellId::new("Spreads", "r_err", "bps_diff"),
        ValueLiteral::Number(0.01),
    );
    let recomp2 = recomp.recompute(&overrides2).unwrap();
    assert!(!recomp2.has_errors());
    let report2 = recomp2.check(&CheckOptions::default()).unwrap();
    assert_eq!(report2.status, CheckStatus::Warnings);
    assert_eq!(report2.error_count, 0);
    assert_eq!(report2.warning_count, 1);
    assert_eq!(
        report2.items[0].code,
        DiagnosticCode::BasisPointsRoundedZero
    );
    assert_eq!(
        report2.items[0].affected_targets,
        vec![r#"Spreads["r_err", "bps_diff"]"#.to_string()]
    );

    // Base CompiledModel remains immutable
    assert_eq!(
        compiled
            .diagnostics(&DiagnosticFilter {
                codes: Some(vec![DiagnosticCode::BasisPointsRoundedZero]),
                ..Default::default()
            })
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_formula_hardcoded_literal_scenario_1_exempt_math_and_unary_signs() {
    let mut tbl = TableSpec::new("Math", "Exempt Dimensionless Math");
    tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    tbl.rows = vec![
        RowSpec::new("a").with_cell("v", 12.0),
        RowSpec::new("b").with_cell("v", 4.0),
        RowSpec::new("g").with_cell("v", 0.08),
        RowSpec::new("x").with_cell("v", 9.0),
        RowSpec::new("one_plus_g").with_cell("v", CellInput::formula(r#"1 + Math["g", @col]"#)),
        RowSpec::new("growth_rate").with_cell(
            "v",
            CellInput::formula(r#"Math["a", @col] / Math["b", @col] - 1"#),
        ),
        RowSpec::new("midpoint").with_cell(
            "v",
            CellInput::formula(r#"(Math["a", @col] + Math["b", @col]) / 2"#),
        ),
        RowSpec::new("sqrt_pow").with_cell("v", CellInput::formula(r#"Math["x", @col] ^ (1 / 2)"#)),
        RowSpec::new("inv_sq").with_cell("v", CellInput::formula(r#"Math["b", @col] ^ -2"#)),
        RowSpec::new("max_zero").with_cell("v", CellInput::formula(r#"MAX(0, Math["x", @col])"#)),
        RowSpec::new("indicator")
            .with_cell("v", CellInput::formula(r#"IF(Math["x", @col] > 0, 1, 0)"#)),
        RowSpec::new("double_neg_one").with_cell("v", CellInput::formula("--1")),
        RowSpec::new("neg_zero").with_cell("v", CellInput::formula(r#"Math["x", @col] + -0.0"#)),
        RowSpec::new("unary_neg_one").with_cell("v", CellInput::formula(r#"-1 * Math["a", @col]"#)),
        RowSpec::new("unary_neg_two").with_cell("v", CellInput::formula(r#"-2 * Math["b", @col]"#)),
        RowSpec::new("triple_neg_two")
            .with_cell("v", CellInput::formula(r#"---2 + Math["a", @col]"#)),
    ];

    let manifest = simple_manifest("ExemptMathModel", "Main", &["Math"]);
    let compiled = Compiler::compile(&manifest, &[tbl]).unwrap();

    assert_eq!(
        compiled
            .cell_value(
                &TableId::from("Math"),
                &RowId::from("sqrt_pow"),
                &ColId::from("v"),
            )
            .unwrap(),
        CellValue::Number(3.0)
    );
    assert_eq!(
        compiled
            .cell_value(
                &TableId::from("Math"),
                &RowId::from("double_neg_one"),
                &ColId::from("v"),
            )
            .unwrap(),
        CellValue::Number(1.0)
    );

    let report = compiled.check(&CheckOptions::default()).unwrap();
    assert_eq!(report.status, CheckStatus::Clean);
    assert_eq!(report.error_count, 0);
    assert_eq!(report.warning_count, 0);
    assert!(
        compiled
            .diagnostics(&DiagnosticFilter {
                codes: Some(vec![DiagnosticCode::FormulaHardcodedLiteral]),
                ..Default::default()
            })
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_formula_hardcoded_literal_scenario_2_flagged_constants_negatives_and_dedup() {
    let mut tbl = TableSpec::new("Flagged", "Flagged Literals");
    tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    tbl.rows = vec![
        RowSpec::new("x").with_cell("v", 100.0),
        RowSpec::new("y").with_cell("v", 50.0),
        RowSpec::new("rev").with_cell("v", 750_000.0),
        RowSpec::new("unit_conv")
            .with_cell("v", CellInput::formula(r#"Flagged["x", @col] * 2.47105"#)),
        RowSpec::new("calendar_days")
            .with_cell("v", CellInput::formula(r#"Flagged["x", @col] / 365"#)),
        RowSpec::new("bps_scale")
            .with_cell("v", CellInput::formula(r#"Flagged["x", @col] * 10000"#)),
        RowSpec::new("tax_rate")
            .with_cell("v", CellInput::formula(r#"Flagged["x", @col] * 0.21"#)),
        RowSpec::new("growth_mult")
            .with_cell("v", CellInput::formula(r#"Flagged["x", @col] * 1.05"#)),
        RowSpec::new("half_mult")
            .with_cell("v", CellInput::formula(r#"Flagged["x", @col] * 0.5"#)),
        RowSpec::new("half_pow")
            .with_cell("v", CellInput::formula(r#"Flagged["x", @col] ^ 0.5"#)),
        RowSpec::new("threshold_if")
            .with_cell("v", CellInput::formula(r#"IF(Flagged["rev", @col] > 500000, 1, 0)"#)),
        RowSpec::new("unary_neg")
            .with_cell("v", CellInput::formula(r#"Flagged["x", @col] * -0.21"#)),
        RowSpec::new("double_neg_five").with_cell("v", CellInput::formula("--5")),
        RowSpec::new("triple_neg_rate")
            .with_cell("v", CellInput::formula(r#"Flagged["x", @col] * ---0.15"#)),
        RowSpec::new("neg_compound")
            .with_cell("v", CellInput::formula(r#"-(Flagged["x", @col] * 0.35)"#)),
        RowSpec::new("repeated_dedup").with_cell(
            "v",
            CellInput::formula(r#"Flagged["x", @col] * 0.21 + Flagged["y", @col] * 0.21"#),
        ),
        RowSpec::new("multi_order_dedup").with_cell(
            "v",
            CellInput::formula(
                r#"Flagged["x", @col] * 365 + Flagged["y", @col] * 0.21 + Flagged["x", @col] * 365"#,
            ),
        ),
        RowSpec::new("zero_ref_const").with_cell("v", CellInput::formula("0.055 - 0.0495")),
    ];

    let manifest = simple_manifest("FlaggedModel", "Main", &["Flagged"]);
    let compiled = Compiler::compile(&manifest, &[tbl]).unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::FormulaHardcodedLiteral]),
            ..Default::default()
        })
        .unwrap();

    let expected: Vec<(&str, &str)> = vec![
        ("unit_conv", "2.47105"),
        ("calendar_days", "365"),
        ("bps_scale", "10000"),
        ("tax_rate", "0.21"),
        ("growth_mult", "1.05"),
        ("half_mult", "0.5"),
        ("half_pow", "0.5"),
        ("threshold_if", "500000"),
        ("unary_neg", "-0.21"),
        ("double_neg_five", "5"),
        ("triple_neg_rate", "-0.15"),
        ("neg_compound", "0.35"),
        ("repeated_dedup", "0.21"),
        ("multi_order_dedup", "365, 0.21"),
        ("zero_ref_const", "0.055, 0.0495"),
    ];

    assert_eq!(diags.len(), expected.len());
    for (diag, (row, expected_lits)) in diags.iter().zip(&expected) {
        assert_eq!(diag.code, DiagnosticCode::FormulaHardcodedLiteral);
        assert_eq!(diag.severity, DiagnosticSeverity::Warning);
        assert_eq!(diag.origin, None);
        assert_eq!(diag.excel_error, None);
        assert_eq!(diag.is_explicit_na, None);
        assert!(diag.root_causes.is_empty());
        assert_eq!(diag.sheet, Some(SheetId::from("Main")));
        assert_eq!(diag.table, Some(TableId::from("Flagged")));
        assert_eq!(diag.coordinate, Some(CellId::new("Flagged", *row, "v")));
        assert!(
            diag.physical_address
                .as_deref()
                .is_some_and(|addr| !addr.is_empty())
        );
        assert_eq!(
            diag.message,
            format!(
                "Formula contains hardcoded numeric literal(s): {expected_lits}; move constants or assumptions into labeled cells and reference them"
            ),
            "message mismatch for row {row}"
        );
    }
}

#[test]
fn test_formula_hardcoded_literal_scenario_3_exempt_api_slots_and_omission() {
    let mut inputs = TableSpec::new("Inputs", "API Inputs");
    inputs.columns = vec![
        ColumnSpec::new("v").with_header("V"),
        ColumnSpec::new("c2").with_header("C2"),
        ColumnSpec::new("c3").with_header("C3"),
        ColumnSpec::new("c4").with_header("C4"),
    ];
    inputs.rows = vec![
        RowSpec::new("x")
            .with_cell("v", 1234.5678)
            .with_cell("c2", 12.0)
            .with_cell("c3", 13.0)
            .with_cell("c4", 14.0),
        RowSpec::new("r")
            .with_cell("v", 0.05)
            .with_cell("c2", 22.0)
            .with_cell("c3", 23.0)
            .with_cell("c4", 24.0),
        RowSpec::new("n")
            .with_cell("v", 10.0)
            .with_cell("c2", 32.0)
            .with_cell("c3", 33.0)
            .with_cell("c4", 34.0),
        RowSpec::new("pv")
            .with_cell("v", -1000.0)
            .with_cell("c2", 0.0)
            .with_cell("c3", 0.0)
            .with_cell("c4", 0.0),
        RowSpec::new("pmt")
            .with_cell("v", 120.0)
            .with_cell("c2", 0.0)
            .with_cell("c3", 0.0)
            .with_cell("c4", 0.0),
        RowSpec::new("fv")
            .with_cell("v", 0.0)
            .with_cell("c2", 0.0)
            .with_cell("c3", 0.0)
            .with_cell("c4", 0.0),
        RowSpec::new("k")
            .with_cell("v", 20.0)
            .with_cell("c2", 0.0)
            .with_cell("c3", 0.0)
            .with_cell("c4", 0.0),
        RowSpec::new("cf1")
            .with_cell("v", -100.0)
            .with_cell("c2", 10.0)
            .with_cell("c3", 30.0)
            .with_cell("c4", 100.0),
        RowSpec::new("cf2")
            .with_cell("v", 60.0)
            .with_cell("c2", 20.0)
            .with_cell("c3", 20.0)
            .with_cell("c4", 200.0),
        RowSpec::new("cf3")
            .with_cell("v", 60.0)
            .with_cell("c2", 30.0)
            .with_cell("c3", 10.0)
            .with_cell("c4", 300.0),
        RowSpec::new("d1")
            .with_cell("v", CellInput::formula("DATE(2024, 1, 1)"))
            .with_cell("c2", 0.0)
            .with_cell("c3", 0.0)
            .with_cell("c4", 0.0),
        RowSpec::new("d2")
            .with_cell("v", CellInput::formula("DATE(2025, 1, 1)"))
            .with_cell("c2", 0.0)
            .with_cell("c3", 0.0)
            .with_cell("c4", 0.0),
        RowSpec::new("d3")
            .with_cell("v", CellInput::formula("DATE(2026, 1, 1)"))
            .with_cell("c2", 0.0)
            .with_cell("c3", 0.0)
            .with_cell("c4", 0.0),
    ];

    let mut api = TableSpec::new("Api", "Exempt API Slots");
    api.columns = vec![ColumnSpec::new("v").with_header("V")];
    api.rows = vec![
        RowSpec::new("round_pos")
            .with_cell("v", CellInput::formula(r#"ROUND(Inputs["x", "v"], 3)"#)),
        RowSpec::new("round_neg")
            .with_cell("v", CellInput::formula(r#"ROUND(Inputs["x", "v"], -3)"#)),
        RowSpec::new("roundup_pos")
            .with_cell("v", CellInput::formula(r#"ROUNDUP(Inputs["x", "v"], 4)"#)),
        RowSpec::new("rounddown_neg")
            .with_cell("v", CellInput::formula(r#"ROUNDDOWN(Inputs["x", "v"], -4)"#)),
        RowSpec::new("pmt_omit").with_cell(
            "v",
            CellInput::formula(
                r#"PMT(Inputs["r", "v"], Inputs["n", "v"], Inputs["pv", "v"], _, 1)"#,
            ),
        ),
        RowSpec::new("pv_omit").with_cell(
            "v",
            CellInput::formula(
                r#"PV(Inputs["r", "v"], Inputs["n", "v"], Inputs["pmt", "v"], _, 1)"#,
            ),
        ),
        RowSpec::new("fv_omit").with_cell(
            "v",
            CellInput::formula(
                r#"FV(Inputs["r", "v"], Inputs["n", "v"], Inputs["pmt", "v"], _, 1)"#,
            ),
        ),
        RowSpec::new("nper_omit").with_cell(
            "v",
            CellInput::formula(
                r#"NPER(Inputs["r", "v"], Inputs["pmt", "v"], Inputs["pv", "v"], _, 1)"#,
            ),
        ),
        RowSpec::new("rate_omit_guess").with_cell(
            "v",
            CellInput::formula(
                r#"RATE(Inputs["n", "v"], Inputs["pmt", "v"], Inputs["pv", "v"], _, _, 0.05)"#,
            ),
        ),
        RowSpec::new("rate_type_neg_guess").with_cell(
            "v",
            CellInput::formula(
                r#"RATE(Inputs["n", "v"], Inputs["pmt", "v"], Inputs["pv", "v"], _, 1, -0.05)"#,
            ),
        ),
        RowSpec::new("irr_pos_guess").with_cell(
            "v",
            CellInput::formula(r#"IRR(Inputs["cf1".."cf3", "v"], 0.05)"#),
        ),
        RowSpec::new("irr_neg_guess").with_cell(
            "v",
            CellInput::formula(r#"IRR(Inputs["cf1".."cf3", "v"], -0.2)"#),
        ),
        RowSpec::new("xirr_pos_guess").with_cell(
            "v",
            CellInput::formula(
                r#"XIRR(Inputs["cf1".."cf3", "v"], Inputs["d1".."d3", "v"], 0.05)"#,
            ),
        ),
        RowSpec::new("xirr_neg_guess").with_cell(
            "v",
            CellInput::formula(
                r#"XIRR(Inputs["cf1".."cf3", "v"], Inputs["d1".."d3", "v"], -0.2)"#,
            ),
        ),
        RowSpec::new("yf_0").with_cell(
            "v",
            CellInput::formula(r#"YEARFRAC(Inputs["d1", "v"], Inputs["d2", "v"], 0)"#),
        ),
        RowSpec::new("yf_1").with_cell(
            "v",
            CellInput::formula(r#"YEARFRAC(Inputs["d1", "v"], Inputs["d2", "v"], 1)"#),
        ),
        RowSpec::new("yf_2").with_cell(
            "v",
            CellInput::formula(r#"YEARFRAC(Inputs["d1", "v"], Inputs["d2", "v"], 2)"#),
        ),
        RowSpec::new("yf_3").with_cell(
            "v",
            CellInput::formula(r#"YEARFRAC(Inputs["d1", "v"], Inputs["d2", "v"], 3)"#),
        ),
        RowSpec::new("yf_4").with_cell(
            "v",
            CellInput::formula(r#"YEARFRAC(Inputs["d1", "v"], Inputs["d2", "v"], 4)"#),
        ),
        RowSpec::new("xlookup_omit_match").with_cell(
            "v",
            CellInput::formula(
                r#"XLOOKUP(Inputs["k", "v"], Inputs["cf1".."cf3", "c2"], Inputs["cf1".."cf3", "c4"], _, -1)"#,
            ),
        ),
        RowSpec::new("xlookup_search_mode").with_cell(
            "v",
            CellInput::formula(
                r#"XLOOKUP(Inputs["k", "v"], Inputs["cf1".."cf3", "c3"], Inputs["cf1".."cf3", "c4"], _, 0, -2)"#,
            ),
        ),
        RowSpec::new("xmatch_both").with_cell(
            "v",
            CellInput::formula(r#"XMATCH(Inputs["k", "v"], Inputs["cf1".."cf3", "c2"], -1, 2)"#),
        ),
        RowSpec::new("xmatch_omit").with_cell(
            "v",
            CellInput::formula(r#"XMATCH(Inputs["k", "v"], Inputs["cf1".."cf3", "c3"], _, -2)"#),
        ),
        RowSpec::new("index_1d").with_cell(
            "v",
            CellInput::formula(r#"INDEX(Inputs["cf1".."cf3", "c4"], 3)"#),
        ),
        RowSpec::new("index_2d").with_cell(
            "v",
            CellInput::formula(r#"INDEX(Inputs["x".."n", "v".."c4"], 3, 4)"#),
        ),
        RowSpec::new("date_lit").with_cell("v", CellInput::formula("DATE(2025, 12, 31)")),
        RowSpec::new("pct_25").with_cell(
            "v",
            CellInput::formula(r#"PERCENTILE.INC(Inputs["cf1".."cf3", "c4"], 0.25)"#),
        ),
        RowSpec::new("pct_75").with_cell(
            "v",
            CellInput::formula(r#"PERCENTILE.INC(Inputs["cf1".."cf3", "c4"], 0.75)"#),
        ),
    ];

    let manifest = simple_manifest("ExemptApiModel", "Main", &["Inputs", "Api"]);
    let compiled = Compiler::compile(&manifest, &[inputs.clone(), api]).unwrap();
    let report = compiled.check(&CheckOptions::default()).unwrap();
    assert_eq!(report.status, CheckStatus::Clean);
    assert_eq!(report.error_count, 0);
    assert_eq!(report.warning_count, 0);

    // Direct slot falsification: pass non-{0,1,2,-1,-2} direct numeric literals (3, 4) into
    // TVM `type` and XLOOKUP/XMATCH `match_mode`/`search_mode` slots (which evaluate to runtime #NUM!)
    // to prove slot-based exemption does not depend on `{0, 1, 2, -1, -2}` value exemption.
    let mut slot_probe = TableSpec::new("SlotProbe", "Slot Exemption Falsification");
    slot_probe.columns = vec![ColumnSpec::new("v").with_header("V")];
    slot_probe.rows = vec![
        RowSpec::new("pmt_type_slot").with_cell(
            "v",
            CellInput::formula(
                r#"PMT(Inputs["r", "v"], Inputs["n", "v"], Inputs["pv", "v"], _, 3)"#,
            ),
        ),
        RowSpec::new("pv_type_slot").with_cell(
            "v",
            CellInput::formula(
                r#"PV(Inputs["r", "v"], Inputs["n", "v"], Inputs["pmt", "v"], _, 3)"#,
            ),
        ),
        RowSpec::new("fv_type_slot").with_cell(
            "v",
            CellInput::formula(
                r#"FV(Inputs["r", "v"], Inputs["n", "v"], Inputs["pmt", "v"], _, 3)"#,
            ),
        ),
        RowSpec::new("nper_type_slot").with_cell(
            "v",
            CellInput::formula(
                r#"NPER(Inputs["r", "v"], Inputs["pmt", "v"], Inputs["pv", "v"], _, 3)"#,
            ),
        ),
        RowSpec::new("rate_type_slot").with_cell(
            "v",
            CellInput::formula(
                r#"RATE(Inputs["n", "v"], Inputs["pmt", "v"], Inputs["pv", "v"], _, 3)"#,
            ),
        ),
        RowSpec::new("xlookup_modes").with_cell(
            "v",
            CellInput::formula(
                r#"XLOOKUP(Inputs["k", "v"], Inputs["cf1".."cf3", "c2"], Inputs["cf1".."cf3", "c4"], _, 3, 4)"#,
            ),
        ),
        RowSpec::new("xmatch_modes").with_cell(
            "v",
            CellInput::formula(r#"XMATCH(Inputs["k", "v"], Inputs["cf1".."cf3", "c2"], 3, 4)"#),
        ),
    ];
    let probe_manifest = simple_manifest("SlotProbeModel", "Main", &["Inputs", "SlotProbe"]);
    let probe_compiled = Compiler::compile(&probe_manifest, &[inputs, slot_probe]).unwrap();
    let probe_hardcoded = probe_compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::FormulaHardcodedLiteral]),
            ..Default::default()
        })
        .unwrap();
    assert!(
        probe_hardcoded.is_empty(),
        "expected zero FORMULA_HARDCODED_LITERAL warnings on exempt slots, got: {probe_hardcoded:?}"
    );
}

#[test]
fn test_formula_hardcoded_literal_scenario_4_non_exempt_slots_and_compound_subexpressions() {
    let mut tbl = TableSpec::new("Subexpr", "Non-Exempt & Compound Slots");
    tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    tbl.rows = vec![
        RowSpec::new("d").with_cell("v", CellInput::formula("DATE(2025, 1, 15)")),
        RowSpec::new("x").with_cell("v", 100.0),
        RowSpec::new("k").with_cell("v", 0.0),
        RowSpec::new("rev").with_cell("v", 600_000.0),
        RowSpec::new("a").with_cell("v", 10.0),
        RowSpec::new("b").with_cell("v", 20.0),
        RowSpec::new("c").with_cell("v", 30.0),
        RowSpec::new("r").with_cell("v", 0.05),
        RowSpec::new("n").with_cell("v", 10.0),
        RowSpec::new("pv").with_cell("v", -1000.0),
        RowSpec::new("pmt").with_cell("v", 120.0),
        // Compound subexpressions inside exempt slots MUST be scanned
        RowSpec::new("date_compound").with_cell(
            "v",
            CellInput::formula(r#"DATE(YEAR(Subexpr["d", @col]) + 5, 12, 31)"#),
        ),
        RowSpec::new("index_compound").with_cell(
            "v",
            CellInput::formula(
                r#"INDEX(Subexpr["a".."c", @col], IF(Subexpr["rev", @col] > 500000, 1, 2))"#,
            ),
        ),
        RowSpec::new("round_arg0_flagged").with_cell(
            "v",
            CellInput::formula(r#"ROUND(Subexpr["x", @col] * 1.05, 3)"#),
        ),
        RowSpec::new("round_arg1_compound").with_cell(
            "v",
            CellInput::formula(r#"ROUND(Subexpr["x", @col], Subexpr["k", @col] + 3)"#),
        ),
        RowSpec::new("pmt_fv_non_exempt").with_cell(
            "v",
            CellInput::formula(
                r#"PMT(Subexpr["r", @col], Subexpr["n", @col], Subexpr["pv", @col], 1000, 1)"#,
            ),
        ),
        RowSpec::new("rate_guess_compound").with_cell(
            "v",
            CellInput::formula(
                r#"RATE(Subexpr["n", @col], Subexpr["pmt", @col], Subexpr["pv", @col], _, _, Subexpr["r", @col] + 0.05)"#,
            ),
        ),
        RowSpec::new("pct_k_compound").with_cell(
            "v",
            CellInput::formula(r#"PERCENTILE.INC(Subexpr["a".."c", @col], Subexpr["k", @col] + 0.1)"#),
        ),
        // Non-exempt API functions and relational date comparisons
        RowSpec::new("edate_12").with_cell(
            "v",
            CellInput::formula(r#"EDATE(Subexpr["d", @col], 12)"#),
        ),
        RowSpec::new("eomonth_3").with_cell(
            "v",
            CellInput::formula(r#"EOMONTH(Subexpr["d", @col], 3)"#),
        ),
        RowSpec::new("choose_3").with_cell(
            "v",
            CellInput::formula(
                r#"CHOOSE(3, Subexpr["a", @col], Subexpr["b", @col], Subexpr["c", @col])"#,
            ),
        ),
        RowSpec::new("norm_s_inv_95").with_cell("v", CellInput::formula("NORM.S.INV(0.95)")),
        RowSpec::new("month_eq_12").with_cell(
            "v",
            CellInput::formula(r#"MONTH(Subexpr["d", @col]) = 12"#),
        ),
        // Clean controls via {0, 1, -1}
        RowSpec::new("eomonth_0").with_cell(
            "v",
            CellInput::formula(r#"EOMONTH(Subexpr["d", @col], 0)"#),
        ),
        RowSpec::new("eomonth_neg1").with_cell(
            "v",
            CellInput::formula(r#"EOMONTH(Subexpr["d", @col], -1)"#),
        ),
        RowSpec::new("edate_1").with_cell(
            "v",
            CellInput::formula(r#"EDATE(Subexpr["d", @col], 1)"#),
        ),
    ];

    let manifest = simple_manifest("SubexprModel", "Main", &["Subexpr"]);
    let compiled = Compiler::compile(&manifest, &[tbl]).unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::FormulaHardcodedLiteral]),
            ..Default::default()
        })
        .unwrap();

    let expected: Vec<(&str, &str)> = vec![
        ("date_compound", "5"),
        ("index_compound", "500000"),
        ("round_arg0_flagged", "1.05"),
        ("round_arg1_compound", "3"),
        ("pmt_fv_non_exempt", "1000"),
        ("rate_guess_compound", "0.05"),
        ("pct_k_compound", "0.1"),
        ("edate_12", "12"),
        ("eomonth_3", "3"),
        ("choose_3", "3"),
        ("norm_s_inv_95", "0.95"),
        ("month_eq_12", "12"),
    ];

    let actual: Vec<(&str, &str)> = diags
        .iter()
        .map(|d| {
            (
                d.coordinate.as_ref().unwrap().row.as_str(),
                d.message.as_str(),
            )
        })
        .collect();
    assert_eq!(actual.len(), expected.len(), "unexpected hits: {actual:?}");
    for ((row, msg), (exp_row, exp_lits)) in actual.into_iter().zip(expected) {
        assert_eq!(row, exp_row);
        assert_eq!(
            msg,
            format!(
                "Formula contains hardcoded numeric literal(s): {exp_lits}; move constants or assumptions into labeled cells and reference them"
            )
        );
    }
}

#[test]
fn test_formula_hardcoded_literal_scenario_5_literals_non_numeric_and_non_blocking() {
    let mut clean_tbl = TableSpec::new("Clean", "Literals & Non-Numeric Formula Literals");
    clean_tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    clean_tbl.rows = vec![
        RowSpec::new("days").with_cell("v", 365.0),
        RowSpec::new("tax").with_cell("v", 0.21),
        RowSpec::new("cond").with_cell("v", true),
        RowSpec::new("z").with_cell("v", 1.96),
        RowSpec::new("str_lit").with_cell(
            "v",
            CellInput::formula(r#"IF(Clean["cond", @col], "NM", "N/A")"#),
        ),
        RowSpec::new("bool_lit").with_cell(
            "v",
            CellInput::formula(r#"NORM.S.DIST(Clean["z", @col], TRUE)"#),
        ),
    ];

    let clean_compiled = Compiler::compile(
        &simple_manifest("CleanNonNum", "Main", &["Clean"]),
        &[clean_tbl],
    )
    .unwrap();
    assert_eq!(
        clean_compiled
            .check(&CheckOptions::default())
            .unwrap()
            .status,
        CheckStatus::Clean
    );
    assert!(
        clean_compiled
            .diagnostics(&DiagnosticFilter::default())
            .unwrap()
            .is_empty()
    );

    // Model with FORMULA_HARDCODED_LITERAL warnings only: non-blocking & omitted from layout markdown
    let mut warn_tbl = TableSpec::new("WarnOnly", "Warnings Only");
    warn_tbl.columns = vec![ColumnSpec::new("v").with_header("V")];
    warn_tbl.rows = vec![
        RowSpec::new("rev").with_cell("v", 100.0),
        RowSpec::new("tax").with_cell("v", CellInput::formula(r#"WarnOnly["rev", @col] * 0.21"#)),
    ];
    let warn_compiled = Compiler::compile(
        &simple_manifest("WarnOnlyModel", "Main", &["WarnOnly"]),
        &[warn_tbl],
    )
    .unwrap();

    assert!(!DiagnosticCode::FormulaHardcodedLiteral.is_layout());
    assert!(!warn_compiled.has_errors());
    let bytes = warn_compiled
        .emit_workbook(&EmissionOptions::default().with_strict(true))
        .unwrap();
    assert!(bytes.starts_with(b"PK"));

    let layout_md = warn_compiled
        .to_markdown(&ModelMarkdownOptions {
            detail: ModelMarkdownDetail::Layout,
            ..Default::default()
        })
        .unwrap();
    assert!(layout_md.contains("| Errors: 0 | Warnings: 1\n"));
    assert!(!layout_md.contains("## Diagnostics"));
    assert!(!layout_md.contains("FORMULA_HARDCODED_LITERAL"));
}

#[test]
fn test_formula_hardcoded_literal_scenario_6_check_grouping_summary_and_recompute_parity() {
    // Verify canonical DiagnosticCode::ALL placement (16 variants)
    assert_eq!(DiagnosticCode::ALL.len(), 16);
    assert_eq!(
        DiagnosticCode::FormulaHardcodedLiteral.as_str(),
        "FORMULA_HARDCODED_LITERAL"
    );
    let v_idx = DiagnosticCode::ALL
        .iter()
        .position(|c| *c == DiagnosticCode::VectorLiteralOverride)
        .unwrap();
    assert_eq!(
        DiagnosticCode::ALL[v_idx + 1],
        DiagnosticCode::FormulaHardcodedLiteral
    );
    assert_eq!(
        DiagnosticCode::ALL[v_idx + 2],
        DiagnosticCode::BasisPointsRoundedZero
    );

    // 2 tables x 4 offending cells each = 8 hits (> MAX_CHECK_TARGETS = 5)
    let mut t1 = TableSpec::new("T1", "Table One");
    t1.columns = vec![ColumnSpec::new("v").with_header("V")];
    t1.rows = vec![
        RowSpec::new("base").with_cell("v", 100.0),
        RowSpec::new("r1").with_cell("v", CellInput::formula(r#"T1["base", @col] * 0.15"#)),
        RowSpec::new("r2").with_cell("v", CellInput::formula(r#"T1["base", @col] * 0.21"#)),
        RowSpec::new("r3").with_cell("v", CellInput::formula(r#"T1["base", @col] * 0.25"#)),
        RowSpec::new("r4").with_cell("v", CellInput::formula(r#"T1["base", @col] * 0.30"#)),
    ];

    let mut t2 = TableSpec::new("T2", "Table Two");
    t2.columns = vec![ColumnSpec::new("v").with_header("V")];
    t2.rows = vec![
        RowSpec::new("base").with_cell("v", 200.0),
        RowSpec::new("r1").with_cell("v", CellInput::formula(r#"T2["base", @col] / 365"#)),
        RowSpec::new("r2").with_cell("v", CellInput::formula(r#"T2["base", @col] / 360"#)),
        RowSpec::new("r3").with_cell("v", CellInput::formula(r#"T2["base", @col] * 12"#)),
        RowSpec::new("r4").with_cell("v", CellInput::formula(r#"T2["base", @col] * 52"#)),
    ];

    let manifest = simple_manifest("GroupParityModel", "Main", &["T1", "T2"]);
    let compiled = Arc::new(Compiler::compile(&manifest, &[t1, t2]).unwrap());

    let report = compiled.check(&CheckOptions::default()).unwrap();
    assert_eq!(report.status, CheckStatus::Warnings);
    assert_eq!(report.error_count, 0);
    assert_eq!(report.root_error_count, 0);
    assert_eq!(report.warning_count, 8);
    assert_eq!(report.items.len(), 1);

    let item = &report.items[0];
    assert_eq!(item.code, DiagnosticCode::FormulaHardcodedLiteral);
    assert_eq!(item.severity, DiagnosticSeverity::Warning);
    assert_eq!(item.count, 8);
    assert_eq!(item.root_count, None);
    assert_eq!(item.truncated_count, 3);
    assert_eq!(
        item.affected_targets,
        vec![
            r#"T1["r1", "v"]"#,
            r#"T1["r2", "v"]"#,
            r#"T1["r3", "v"]"#,
            r#"T2["r1", "v"]"#,
            r#"T2["r2", "v"]"#,
        ]
    );
    assert_eq!(
        item.next_action,
        NextAction::Diagnostics {
            codes: vec![DiagnosticCode::FormulaHardcodedLiteral],
            severity: None,
            roots_only: false,
            sheets: Vec::new(),
            tables: Vec::new(),
        }
    );

    // Language-adapted markdown renderers
    let md_rust = report.to_markdown(ActionSyntax::Rust);
    let md_py = report.to_markdown(ActionSyntax::Python);
    let md_ts = report.to_markdown(ActionSyntax::TypeScript);
    assert!(md_rust.contains("`FORMULA_HARDCODED_LITERAL` x8:"));
    assert!(md_rust.contains("(+3 more)"));
    assert!(md_rust.contains("DiagnosticCode::FormulaHardcodedLiteral"));
    assert!(md_py.contains(r#"model.diagnostics(codes=["FORMULA_HARDCODED_LITERAL"])"#));
    assert!(md_ts.contains(r#"model.diagnostics({ codes: ["FORMULA_HARDCODED_LITERAL"] })"#));

    // Sparse summary().diagnostics_by_code
    let summary = compiled.summary();
    assert_eq!(summary.error_count, 0);
    assert_eq!(summary.warning_count, 8);
    assert_eq!(summary.diagnostics_by_code.len(), 1);
    assert_eq!(
        summary
            .diagnostics_by_code
            .get(&DiagnosticCode::FormulaHardcodedLiteral),
        Some(&8)
    );

    // Chained RecomputedModel parity
    let mut overrides1 = IndexMap::new();
    overrides1.insert(CellId::new("T1", "base", "v"), ValueLiteral::Number(250.0));
    let recomp1 = compiled.recompute(&overrides1).unwrap();
    let mut overrides2 = IndexMap::new();
    overrides2.insert(CellId::new("T2", "base", "v"), ValueLiteral::Number(500.0));
    let recomp2 = recomp1.recompute(&overrides2).unwrap();

    assert!(!recomp2.has_errors());
    assert_eq!(recomp2.check(&CheckOptions::default()).unwrap(), report);
    assert_eq!(
        recomp2.diagnostics(&DiagnosticFilter::default()).unwrap(),
        compiled.diagnostics(&DiagnosticFilter::default()).unwrap()
    );
}

#[test]
fn test_multiline_headers_and_cr_cells_layout_metrics_and_header_clip() {
    // 1. Multiline group banner whose full string would overflow 2 columns (33 chars > 24.0),
    //    but whose widest line fits ("Historical Period" = 17 + 1 = 18.0 <= 24.0), avoids false HEADER_CLIP.
    let mut grp_tbl = TableSpec::new("WrappedBanner", "Wrapped Banner");
    grp_tbl.columns = vec![
        ColumnSpec::new("c1")
            .with_group("Historical Period\nActual Results")
            .with_header("2023A"),
        ColumnSpec::new("c2")
            .with_group("Historical Period\nActual Results")
            .with_header("2024A"),
    ];
    grp_tbl.rows = vec![
        RowSpec::new("r1")
            .with_cell("c1", 10.0)
            .with_cell("c2", 20.0),
    ];

    let grp_manifest = simple_manifest("BannerNoFalseClip", "Main", &["WrappedBanner"]);
    let grp_compiled = Compiler::compile(&grp_manifest, &[grp_tbl]).unwrap();
    let clip_diags = grp_compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::HeaderClip]),
            ..Default::default()
        })
        .unwrap();
    assert!(
        clip_diags.is_empty(),
        "wrapped multiline group banner fitting per-line width must not emit HEADER_CLIP: {clip_diags:?}"
    );

    // 2. Multiline column headers and group banners scale estimated print height in layout_metrics.rs
    //    even when the table has ZERO wrapped body cells (table_has_wraps == false).
    //    Construct a portrait FitPage sheet with enough rows that single-line headers have higher v_pct
    //    than identical tables whose column headers and group banner span multiple lines.
    let build_print_model = |group_label: &str, col_header: &str, body_text: &str| {
        let mut tbl = TableSpec::new("HeightTbl", "Height Table");
        tbl.columns = vec![
            ColumnSpec::descriptor("item", "Line Item"),
            ColumnSpec::new("c1")
                .with_group(group_label)
                .with_header(col_header),
            ColumnSpec::new("c2")
                .with_group(group_label)
                .with_header("2025E"),
        ];
        for i in 1..=45 {
            tbl.rows.push(
                RowSpec::new(format!("r{i}"))
                    .with_cell("item", body_text)
                    .with_cell("c1", i as f64)
                    .with_cell("c2", (i * 2) as f64),
            );
        }

        let manifest = ProjectManifest {
            model_name: "MultilinePrintHeight".to_string(),
            theme: ThemeSpec::default(),
            sheets: vec![SheetSpec {
                name: "PrintSheet".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: Some(SheetPrintSpec {
                    paper_size: PaperSize::Letter,
                    orientation: PageOrientation::Portrait,
                    fit: PrintFitMode::FitPage,
                    center_horizontally: true,
                    header: None,
                    footer: None,
                }),
                bands: vec![BandSpec::single("HeightTbl")],
            }],
        };

        Compiler::compile(&manifest, &[tbl]).unwrap()
    };

    let extract_v_pct = |compiled: &f8_core::compiler::CompiledModel| -> u32 {
        let md = compiled
            .to_markdown(&ModelMarkdownOptions {
                detail: ModelMarkdownDetail::Layout,
                ..Default::default()
            })
            .unwrap();
        // Layout markdown prints `v:~<N>%` for FitPage sheets
        let marker = "v:~";
        let start = md
            .find(marker)
            .unwrap_or_else(|| panic!("expected '{marker}' in layout markdown:\n{md}"))
            + marker.len();
        let end = md[start..].find('%').unwrap() + start;
        md[start..end].parse::<u32>().unwrap()
    };

    let single_hdr_model = build_print_model("Historical", "Revenue", "Plain");
    assert!(
        single_hdr_model
            .layout_map
            .cells
            .values()
            .all(|c| !c.wrap_text),
        "baseline model must have zero wrapped body cells"
    );
    let single_v_pct = extract_v_pct(&single_hdr_model);

    // 10-line column header + 10-line group banner with ZERO wrapped body cells noticeably lowers v_pct
    let multi_hdr_model = build_print_model(
        "H1\nH2\nH3\nH4\nH5\nH6\nH7\nH8\nH9\nH10",
        "L1\r\nL2\r\nL3\r\nL4\r\nL5\r\nL6\r\nL7\r\nL8\r\nL9\r\nL10",
        "Plain",
    );
    assert!(
        multi_hdr_model
            .layout_map
            .cells
            .values()
            .all(|c| !c.wrap_text),
        "multiline-header model must still have zero wrapped body cells (table_has_wraps == false)"
    );
    let multi_v_pct = extract_v_pct(&multi_hdr_model);
    assert!(
        multi_v_pct < single_v_pct,
        "multiline header rows must increase estimated height and lower v_pct (single={single_v_pct}%, multi={multi_v_pct}%)"
    );

    // 3. Standalone \r body cells scale estimated print height identically to \n body cells
    let cr_body_model = build_print_model("Historical", "Revenue", "Alpha\rBeta");
    let lf_body_model = build_print_model("Historical", "Revenue", "Alpha\nBeta");
    let cr_v_pct = extract_v_pct(&cr_body_model);
    let lf_v_pct = extract_v_pct(&lf_body_model);
    assert_eq!(
        cr_v_pct, lf_v_pct,
        "standalone \\r body cells must estimate identical print height to \\n (cr={cr_v_pct}%, lf={lf_v_pct}%)"
    );
    assert!(
        cr_v_pct < single_v_pct,
        "standalone \\r 2-line body cells must scale print height vs single-line (cr={cr_v_pct}%, single={single_v_pct}%)"
    );
}

#[test]
fn test_custom_registry_error_attribution_na_escalation_custom_count_and_strict_emission() {
    use f8_core::functions::VariadicRule;

    #[derive(Debug)]
    struct MyIsPos;
    static MY_IS_POS_PARAMS: [ParameterDef; 1] = [ParameterDef::required(
        "x",
        "Number",
        ParamKind::Scalar,
        ParamType::Number,
    )];
    impl ExcelFunction for MyIsPos {
        fn name(&self) -> &'static str {
            "MY_IS_POS"
        }
        fn category(&self) -> FunctionCategory {
            FunctionCategory::Logical
        }
        fn parameters(&self) -> &'static [ParameterDef] {
            &MY_IS_POS_PARAMS
        }
        fn return_type(&self) -> Option<ValueType> {
            Some(ValueType::Boolean)
        }
        fn evaluate(
            &self,
            args: &[FunctionArg<'_>],
            ctx: &dyn EvalContext,
        ) -> Result<CellValue, FunctionError> {
            let val = args[0].eval_scalar(self.name(), "x", 1, ctx)?;
            match val.strict_number() {
                Ok(n) => Ok(CellValue::Boolean(n > 0.0)),
                Err(e) => Ok(CellValue::Error(e)),
            }
        }
    }

    #[derive(Debug)]
    struct CustomErr;
    static EMPTY_PARAMS: [ParameterDef; 0] = [];
    impl ExcelFunction for CustomErr {
        fn name(&self) -> &'static str {
            "CUSTOM_ERR"
        }
        fn category(&self) -> FunctionCategory {
            FunctionCategory::Math
        }
        fn parameters(&self) -> &'static [ParameterDef] {
            &EMPTY_PARAMS
        }
        fn return_type(&self) -> Option<ValueType> {
            Some(ValueType::Number)
        }
        fn evaluate(
            &self,
            _args: &[FunctionArg<'_>],
            _ctx: &dyn EvalContext,
        ) -> Result<CellValue, FunctionError> {
            Ok(CellValue::Error(ExcelError::Div0))
        }
    }

    #[derive(Debug)]
    struct FailNum;
    impl ExcelFunction for FailNum {
        fn name(&self) -> &'static str {
            "FAIL_NUM"
        }
        fn category(&self) -> FunctionCategory {
            FunctionCategory::Math
        }
        fn parameters(&self) -> &'static [ParameterDef] {
            &EMPTY_PARAMS
        }
        fn return_type(&self) -> Option<ValueType> {
            Some(ValueType::Number)
        }
        fn evaluate(
            &self,
            _args: &[FunctionArg<'_>],
            _ctx: &dyn EvalContext,
        ) -> Result<CellValue, FunctionError> {
            Ok(CellValue::Error(ExcelError::Num))
        }
    }

    #[derive(Debug)]
    struct ZeroCount;
    static ZERO_COUNT_PARAMS: [ParameterDef; 1] = [ParameterDef::required(
        "value",
        "Value or range",
        ParamKind::ScalarOrRange,
        ParamType::Any,
    )];
    impl ExcelFunction for ZeroCount {
        fn name(&self) -> &'static str {
            "COUNT"
        }
        fn category(&self) -> FunctionCategory {
            FunctionCategory::Math
        }
        fn parameters(&self) -> &'static [ParameterDef] {
            &ZERO_COUNT_PARAMS
        }
        fn return_type(&self) -> Option<ValueType> {
            Some(ValueType::Number)
        }
        fn variadic_rule(&self) -> VariadicRule {
            VariadicRule::Single
        }
        fn evaluate(
            &self,
            _args: &[FunctionArg<'_>],
            _ctx: &dyn EvalContext,
        ) -> Result<CellValue, FunctionError> {
            Ok(CellValue::Number(0.0))
        }
    }

    let mut reg = FunctionRegistry::standard();
    reg.register(Arc::new(MyIsPos));
    reg.register(Arc::new(CustomErr));
    reg.register(Arc::new(FailNum));

    let mut tbl = TableSpec::new("T", "Custom Diagnostics");
    tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    tbl.rows = vec![
        RowSpec::new("driver").with_cell("c1", 1.0),
        RowSpec::new("na_src").with_cell("c1", CellInput::formula("NA()")),
        RowSpec::new("via_custom_if").with_cell(
            "c1",
            CellInput::formula(r#"IF(MY_IS_POS(1), T["na_src", "c1"], 0)"#),
        ),
        RowSpec::new("div0_src").with_cell("c1", CellInput::formula("1 / 0")),
        RowSpec::new("via_custom_iferror").with_cell(
            "c1",
            CellInput::formula(r#"IFERROR(CUSTOM_ERR(), T["div0_src", "c1"])"#),
        ),
        RowSpec::new("na_unprop").with_cell("c1", CellInput::formula("NA()")),
        RowSpec::new("fail_plus_na").with_cell(
            "c1",
            CellInput::formula(r#"FAIL_NUM() + T["na_unprop", "c1"]"#),
        ),
        RowSpec::new("custom_if_na_guard")
            .with_cell("c1", CellInput::formula("IF(MY_IS_POS(1), NA(), 0)")),
    ];

    let manifest = simple_manifest("CustomDiagModel", "Main", &["T"]);
    let compiled = Arc::new(Compiler::compile_with_registry(&manifest, &[tbl], &reg).unwrap());

    let mut ov = IndexMap::new();
    ov.insert(CellId::new("T", "driver", "c1"), ValueLiteral::Number(2.0));
    let recomputed = compiled.recompute(&ov).unwrap();

    let na_src = CellId::new("T", "na_src", "c1");
    let div0_src = CellId::new("T", "div0_src", "c1");
    let fail_plus_na = CellId::new("T", "fail_plus_na", "c1");

    let assert_errored_diags = |diags: &[f8_core::compiler::compiled::Diagnostic],
                                errors: &[f8_core::compiler::compiled::CellError],
                                check: &f8_core::compiler::compiled::CheckReport,
                                has_err: bool| {
        assert!(has_err);
        let by_row: BTreeMap<String, _> = diags
            .iter()
            .map(|d| (d.coordinate.as_ref().unwrap().row.as_str().to_string(), d))
            .collect();

        // via_custom_if -> Propagated [na_src]
        let via_if = by_row["via_custom_if"];
        assert_eq!(via_if.severity, DiagnosticSeverity::Error);
        assert_eq!(via_if.origin, Some(RuntimeErrorOrigin::Propagated));
        assert_eq!(via_if.root_causes, vec![na_src.clone()]);

        // na_src escalated to Error with is_explicit_na == Some(true)
        let d_na_src = by_row["na_src"];
        assert_eq!(d_na_src.severity, DiagnosticSeverity::Error);
        assert_eq!(d_na_src.origin, Some(RuntimeErrorOrigin::Root));
        assert_eq!(d_na_src.is_explicit_na, Some(true));

        // via_custom_iferror -> Propagated [div0_src]
        let via_iferr = by_row["via_custom_iferror"];
        assert_eq!(via_iferr.severity, DiagnosticSeverity::Error);
        assert_eq!(via_iferr.origin, Some(RuntimeErrorOrigin::Propagated));
        assert_eq!(via_iferr.root_causes, vec![div0_src.clone()]);

        // fail_plus_na -> Root (#NUM!, root_causes == [])
        let d_fail = by_row["fail_plus_na"];
        assert_eq!(d_fail.severity, DiagnosticSeverity::Error);
        assert_eq!(d_fail.origin, Some(RuntimeErrorOrigin::Root));
        assert_eq!(d_fail.excel_error, Some(ExcelError::Num));
        assert!(d_fail.root_causes.is_empty());

        // na_unprop and custom_if_na_guard stay Warning with is_explicit_na == Some(true)
        for row in ["na_unprop", "custom_if_na_guard"] {
            let d = by_row[row];
            assert_eq!(d.severity, DiagnosticSeverity::Warning, "row {row}");
            assert_eq!(d.origin, Some(RuntimeErrorOrigin::Root), "row {row}");
            assert_eq!(d.is_explicit_na, Some(true), "row {row}");
        }

        // errors() parity
        let err_by_row: BTreeMap<String, _> = errors
            .iter()
            .map(|e| (e.coordinate.row.as_str().to_string(), e))
            .collect();
        assert_eq!(
            err_by_row["via_custom_if"].origin,
            RuntimeErrorOrigin::Propagated
        );
        assert_eq!(
            err_by_row["via_custom_if"].root_causes,
            vec![na_src.clone()]
        );
        assert_eq!(
            err_by_row["via_custom_iferror"].origin,
            RuntimeErrorOrigin::Propagated
        );
        assert_eq!(
            err_by_row["via_custom_iferror"].root_causes,
            vec![div0_src.clone()]
        );
        assert_eq!(err_by_row["fail_plus_na"].origin, RuntimeErrorOrigin::Root);
        assert!(err_by_row["fail_plus_na"].root_causes.is_empty());

        // check() counts: 5 Error (3 roots: na_src, div0_src, fail_plus_na; 2 propagated), 2 Warning (na_unprop, custom_if_na_guard)
        assert_eq!(check.status, CheckStatus::Errors);
        assert_eq!(check.error_count, 5);
        assert_eq!(check.root_error_count, 3);
        assert_eq!(check.warning_count, 2);
    };

    let rt_filter = DiagnosticFilter {
        codes: Some(vec![DiagnosticCode::RuntimeError]),
        ..Default::default()
    };
    assert_errored_diags(
        &compiled.diagnostics(&rt_filter).unwrap(),
        &compiled.errors(),
        &compiled.check(&CheckOptions::default()).unwrap(),
        compiled.has_errors(),
    );
    assert_errored_diags(
        &recomputed.diagnostics(&rt_filter).unwrap(),
        &recomputed.errors(),
        &recomputed.check(&CheckOptions::default()).unwrap(),
        recomputed.has_errors(),
    );

    let summary = compiled.summary();
    assert_eq!(summary.error_count, 5);
    assert_eq!(summary.root_error_count, 3);
    assert_eq!(summary.warning_count, 2);

    // Strict emission on errored model reports exact root count and sample roots
    let strict_err = compiled
        .emit_workbook(&EmissionOptions::new().with_strict(true))
        .expect_err("strict emission must fail on errored model");
    assert!(matches!(
        strict_err,
        CompilerError::Emission(EmissionError::StrictCheckFailed {
            error_count: 5,
            root_error_count: 3,
            ref sample_roots,
        }) if *sample_roots == vec![na_src.clone(), div0_src.clone(), fail_plus_na.clone()]
    ));

    // Clean model with only unpropagated custom_if_na_guard: has_errors() == false and strict emission succeeds
    let mut guard_tbl = TableSpec::new("T", "Custom Guard Only");
    guard_tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    guard_tbl.rows = vec![
        RowSpec::new("driver").with_cell("c1", 1.0),
        RowSpec::new("custom_if_na_guard")
            .with_cell("c1", CellInput::formula("IF(MY_IS_POS(1), NA(), 0)")),
    ];
    let guard_compiled =
        Arc::new(Compiler::compile_with_registry(&manifest, &[guard_tbl], &reg).unwrap());
    let guard_recomputed = guard_compiled.recompute(&ov).unwrap();

    assert!(!guard_compiled.has_errors());
    assert!(!guard_recomputed.has_errors());
    assert_eq!(guard_compiled.summary().error_count, 0);
    assert_eq!(guard_compiled.summary().warning_count, 1);
    assert_eq!(
        guard_compiled
            .check(&CheckOptions::default())
            .unwrap()
            .status,
        CheckStatus::Warnings
    );
    assert_eq!(
        guard_recomputed
            .check(&CheckOptions::default())
            .unwrap()
            .status,
        CheckStatus::Warnings
    );
    assert!(
        guard_compiled
            .emit_workbook(&EmissionOptions::new().with_strict(true))
            .is_ok()
    );

    // Separate model overriding "COUNT" to return 0.0 on a numeric range where standard COUNT returns 1.0
    let mut count_reg = FunctionRegistry::standard();
    count_reg.register(Arc::new(ZeroCount));

    let mut count_tbl = TableSpec::new("T", "Custom Count");
    count_tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    count_tbl.rows = vec![
        RowSpec::new("driver").with_cell("c1", 1.0),
        RowSpec::new("num_cell").with_cell("c1", 10.0),
        RowSpec::new("div0_src").with_cell("c1", CellInput::formula("1 / 0")),
        RowSpec::new("via_custom_count").with_cell(
            "c1",
            CellInput::formula(r#"IF(COUNT(T["num_cell", "c1"]) = 0, T["div0_src", "c1"], 1)"#),
        ),
    ];
    let count_compiled =
        Arc::new(Compiler::compile_with_registry(&manifest, &[count_tbl], &count_reg).unwrap());
    let count_recomputed = count_compiled.recompute(&ov).unwrap();

    for (label, diags, errors, check, has_err) in [
        (
            "compiled",
            count_compiled.diagnostics(&rt_filter).unwrap(),
            count_compiled.errors(),
            count_compiled.check(&CheckOptions::default()).unwrap(),
            count_compiled.has_errors(),
        ),
        (
            "recomputed",
            count_recomputed.diagnostics(&rt_filter).unwrap(),
            count_recomputed.errors(),
            count_recomputed.check(&CheckOptions::default()).unwrap(),
            count_recomputed.has_errors(),
        ),
    ] {
        assert!(has_err, "{label}");
        let d_via = diags
            .iter()
            .find(|d| d.coordinate.as_ref().unwrap().row.as_str() == "via_custom_count")
            .unwrap();
        assert_eq!(
            d_via.origin,
            Some(RuntimeErrorOrigin::Propagated),
            "{label}"
        );
        assert_eq!(d_via.root_causes, vec![div0_src.clone()], "{label}");
        let e_via = errors
            .iter()
            .find(|e| e.coordinate.row.as_str() == "via_custom_count")
            .unwrap();
        assert_eq!(e_via.origin, RuntimeErrorOrigin::Propagated, "{label}");
        assert_eq!(e_via.root_causes, vec![div0_src.clone()], "{label}");
        assert_eq!(check.error_count, 2, "{label}");
        assert_eq!(check.root_error_count, 1, "{label}");
    }
    let count_summary = count_compiled.summary();
    assert_eq!(count_summary.error_count, 2);
    assert_eq!(count_summary.root_error_count, 1);
    assert_eq!(count_summary.warning_count, 0);

    let count_strict_err = count_compiled
        .emit_workbook(&EmissionOptions::new().with_strict(true))
        .expect_err("strict emission must fail on custom COUNT error model");
    assert!(matches!(
        count_strict_err,
        CompilerError::Emission(EmissionError::StrictCheckFailed {
            error_count: 2,
            root_error_count: 1,
            ref sample_roots,
        }) if *sample_roots == vec![div0_src.clone()]
    ));
}

#[test]
fn test_unknown_outcome_short_circuit_iferror_tail_vs_nested_count_fallback_and_error_match_guard()
{
    #[derive(Debug)]
    struct ConstValFn {
        name: &'static str,
        val: CellValue,
    }
    static NO_PARAMS: [ParameterDef; 0] = [];
    impl ExcelFunction for ConstValFn {
        fn name(&self) -> &'static str {
            self.name
        }
        fn category(&self) -> FunctionCategory {
            FunctionCategory::Math
        }
        fn parameters(&self) -> &'static [ParameterDef] {
            &NO_PARAMS
        }
        fn return_type(&self) -> Option<ValueType> {
            Some(ValueType::Number)
        }
        fn evaluate(
            &self,
            _args: &[FunctionArg<'_>],
            _ctx: &dyn EvalContext,
        ) -> Result<CellValue, FunctionError> {
            Ok(self.val.clone())
        }
    }

    let mut base_reg = FunctionRegistry::standard();
    base_reg.register(Arc::new(ConstValFn {
        name: "FAIL_NUM",
        val: CellValue::Error(ExcelError::Num),
    }));
    base_reg.register(Arc::new(ConstValFn {
        name: "CUSTOM_ERR",
        val: CellValue::Error(ExcelError::Div0),
    }));
    base_reg.register(Arc::new(ConstValFn {
        name: "CUSTOM_OK",
        val: CellValue::Number(42.0),
    }));
    base_reg.register(Arc::new(ConstValFn {
        name: "SWITCHABLE",
        val: CellValue::Error(ExcelError::Num),
    }));

    let mut tbl = TableSpec::new("T", "Unknown Soundness");
    tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    tbl.rows = vec![
        RowSpec::new("driver").with_cell("c1", 1.0),
        RowSpec::new("lookup_key").with_cell("c1", 1.0),
        RowSpec::new("na_guard").with_cell("c1", CellInput::formula("NA()")),
        RowSpec::new("div0_src").with_cell("c1", CellInput::formula("1 / 0")),
        RowSpec::new("bin_arith")
            .with_cell("c1", CellInput::formula(r#"FAIL_NUM() + T["na_guard", "c1"]"#)),
        RowSpec::new("bin_cmp")
            .with_cell("c1", CellInput::formula(r#"FAIL_NUM() = T["na_guard", "c1"]"#)),
        RowSpec::new("eager_sum")
            .with_cell("c1", CellInput::formula(r#"SUM(FAIL_NUM(), T["na_guard", "c1"])"#)),
        RowSpec::new("tail_iferror")
            .with_cell("c1", CellInput::formula(r#"IFERROR(CUSTOM_ERR(), T["div0_src", "c1"])"#)),
        RowSpec::new("tail_iferror_in_if").with_cell(
            "c1",
            CellInput::formula(r#"IF(TRUE, IFERROR(CUSTOM_ERR(), T["div0_src", "c1"]), 0)"#),
        ),
        RowSpec::new("tail_iferror_in_choose").with_cell(
            "c1",
            CellInput::formula(r#"CHOOSE(1, IFERROR(CUSTOM_ERR(), T["div0_src", "c1"]))"#),
        ),
        RowSpec::new("tail_iferror_in_xlookup").with_cell(
            "c1",
            CellInput::formula(
                r#"XLOOKUP(999, T["lookup_key".."lookup_key", "c1"], T["lookup_key".."lookup_key", "c1"], IFERROR(CUSTOM_ERR(), T["div0_src", "c1"]))"#,
            ),
        ),
        RowSpec::new("nested_iferror").with_cell(
            "c1",
            CellInput::formula(r#"IFERROR(CUSTOM_OK(), T["na_guard", "c1"]) + NA()"#),
        ),
        RowSpec::new("switch_expr")
            .with_cell("c1", CellInput::formula(r#"SWITCHABLE() + T["na_guard", "c1"]"#)),
    ];

    let manifest = simple_manifest("UnknownSoundness", "Main", &["T"]);
    let compiled = Arc::new(Compiler::compile_with_registry(&manifest, &[tbl], &base_reg).unwrap());

    let mut ov_driver = IndexMap::new();
    ov_driver.insert(CellId::new("T", "driver", "c1"), ValueLiteral::Number(99.0));

    // 1. Recompute with standard_ref() so custom functions are absent from active tracing registry
    let r_std = compiled
        .recompute_with_registry(&ov_driver, FunctionRegistry::standard_ref())
        .unwrap();

    let rt_filter = DiagnosticFilter {
        codes: Some(vec![DiagnosticCode::RuntimeError]),
        ..Default::default()
    };
    let std_diags = r_std.diagnostics(&rt_filter).unwrap();
    let std_by_row: BTreeMap<String, _> = std_diags
        .iter()
        .map(|d| (d.coordinate.as_ref().unwrap().row.as_str().to_string(), d))
        .collect();
    let std_errors = r_std.errors();
    let std_err_by_row: BTreeMap<String, _> = std_errors
        .iter()
        .map(|e| (e.coordinate.row.as_str().to_string(), e))
        .collect();

    for row in [
        "bin_arith",
        "bin_cmp",
        "eager_sum",
        "nested_iferror",
        "switch_expr",
    ] {
        let d = std_by_row[row];
        assert_eq!(d.origin, Some(RuntimeErrorOrigin::Root), "diag row {row}");
        assert!(d.root_causes.is_empty(), "diag row {row} root_causes");
        let e = std_err_by_row[row];
        assert_eq!(e.origin, RuntimeErrorOrigin::Root, "err row {row}");
        assert!(e.root_causes.is_empty(), "err row {row} root_causes");
    }

    let d_na_guard = std_by_row["na_guard"];
    assert_eq!(d_na_guard.severity, DiagnosticSeverity::Warning);
    assert_eq!(d_na_guard.origin, Some(RuntimeErrorOrigin::Root));
    assert_eq!(d_na_guard.is_explicit_na, Some(true));

    let div0_src = CellId::new("T", "div0_src", "c1");
    for row in [
        "tail_iferror",
        "tail_iferror_in_if",
        "tail_iferror_in_choose",
        "tail_iferror_in_xlookup",
    ] {
        let d = std_by_row[row];
        assert_eq!(
            d.origin,
            Some(RuntimeErrorOrigin::Propagated),
            "diag row {row}"
        );
        assert_eq!(d.root_causes, vec![div0_src.clone()], "diag row {row}");
        let e = std_err_by_row[row];
        assert_eq!(e.origin, RuntimeErrorOrigin::Propagated, "err row {row}");
        assert_eq!(e.root_causes, vec![div0_src.clone()], "err row {row}");
    }

    // 2. Switched registry where SWITCHABLE() returns 1.0 so tracing switch_expr yields Some(Na)
    //    while active cell value is Error(Num) -> trace.as_error() == Some(error) guard keeps it Root.
    let mut reg_switched = base_reg.clone();
    reg_switched.register(Arc::new(ConstValFn {
        name: "SWITCHABLE",
        val: CellValue::Number(1.0),
    }));
    let r_switched = compiled
        .recompute_with_registry(&ov_driver, &reg_switched)
        .unwrap();
    let sw_diags = r_switched.diagnostics(&rt_filter).unwrap();
    let sw_by_row: BTreeMap<String, _> = sw_diags
        .iter()
        .map(|d| (d.coordinate.as_ref().unwrap().row.as_str().to_string(), d))
        .collect();
    let d_switch = sw_by_row["switch_expr"];
    assert_eq!(d_switch.origin, Some(RuntimeErrorOrigin::Root));
    assert_eq!(d_switch.excel_error, Some(ExcelError::Num));
    assert!(d_switch.root_causes.is_empty());
    let d_sw_na = sw_by_row["na_guard"];
    assert_eq!(d_sw_na.severity, DiagnosticSeverity::Warning);
    assert_eq!(d_sw_na.is_explicit_na, Some(true));
    let sw_err = r_switched
        .errors()
        .into_iter()
        .find(|e| e.coordinate.row.as_str() == "switch_expr")
        .unwrap();
    assert_eq!(sw_err.origin, RuntimeErrorOrigin::Root);
    assert_eq!(sw_err.error, ExcelError::Num);
    assert!(sw_err.root_causes.is_empty());

    // 3. Missing-COUNT fallback: standard model recomputed with empty FunctionRegistry::new()
    //    COUNT returns TraceOutcome::Unknown rather than fabricating ExcelError::Value.
    let mut count_tbl = TableSpec::new("T", "Missing Count Fallback");
    count_tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    count_tbl.rows = vec![
        RowSpec::new("driver").with_cell("c1", 1.0),
        RowSpec::new("num_cell").with_cell("c1", 10.0),
        RowSpec::new("na_guard").with_cell("c1", CellInput::formula("NA()")),
        RowSpec::new("count_nested_iferror").with_cell(
            "c1",
            CellInput::formula(
                r#"IFERROR(COUNT(T["num_cell", "c1"]), T["na_guard", "c1"]) + NA()"#,
            ),
        ),
    ];
    let count_compiled = Arc::new(Compiler::compile(&manifest, &[count_tbl]).unwrap());
    let empty_reg = FunctionRegistry::new();
    let r_empty = count_compiled
        .recompute_with_registry(&ov_driver, &empty_reg)
        .unwrap();

    let empty_diags = r_empty.diagnostics(&rt_filter).unwrap();
    let empty_by_row: BTreeMap<String, _> = empty_diags
        .iter()
        .map(|d| (d.coordinate.as_ref().unwrap().row.as_str().to_string(), d))
        .collect();
    let d_cni = empty_by_row["count_nested_iferror"];
    assert_eq!(d_cni.origin, Some(RuntimeErrorOrigin::Root));
    assert!(d_cni.root_causes.is_empty());
    let d_empty_na = empty_by_row["na_guard"];
    assert_eq!(d_empty_na.severity, DiagnosticSeverity::Warning);
    assert_eq!(d_empty_na.is_explicit_na, Some(true));
    let empty_err = r_empty
        .errors()
        .into_iter()
        .find(|e| e.coordinate.row.as_str() == "count_nested_iferror")
        .unwrap();
    assert_eq!(empty_err.origin, RuntimeErrorOrigin::Root);
    assert!(empty_err.root_causes.is_empty());
}

#[test]
fn test_subtotal_double_count_mixed_sum_plus_and_nested_sum_positive_and_negative_controls() {
    let mut tbl = TableSpec::new("T", "Mixed SUM and + Double Count");
    tbl.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    tbl.rows = vec![
        RowSpec::new("a").with_cell("c1", 10.0),
        RowSpec::new("b").with_cell("c1", 20.0),
        RowSpec::new("sub").with_expr(r#"SUM(T["a".."b", @col])"#),
        RowSpec::new("c").with_cell("c1", 30.0),
        RowSpec::new("other").with_cell("c1", 5.0),
        // 8 positive patterns
        RowSpec::new("bad1").with_expr(r#"SUM(T["a".."b", @col]) + T["sub", @col]"#),
        RowSpec::new("bad1_rev").with_expr(r#"T["sub", @col] + SUM(T["a".."b", @col])"#),
        RowSpec::new("bad2").with_expr(r#"SUM(T["a".."b", @col]) + SUM(T["sub".."c", @col])"#),
        RowSpec::new("bad3").with_expr(r#"SUM(T["a", @col] + T["b", @col], T["sub", @col])"#),
        RowSpec::new("bad4").with_expr(r#"SUM(SUM(T["a".."b", @col]), T["sub", @col])"#),
        RowSpec::new("bad5")
            .with_expr(r#"SUM(T["a".."b", @col]) - T["other", @col] + T["sub", @col]"#),
        RowSpec::new("bad6").with_expr(
            r#"SUM(T["a".."b", @col], MAX(T["a", @col] + T["b", @col] + T["sub", @col], 0))"#,
        ),
        RowSpec::new("bad7")
            .with_expr(r#"SUM(T["a".."b", @col]) + IF(TRUE, SUM(T["a".."sub", @col]), 0)"#),
        // 7 negative controls on T
        RowSpec::new("neg1").with_expr(r#"SUM(T["a".."b", @col]) - T["sub", @col]"#),
        RowSpec::new("neg2").with_expr(r#"-SUM(T["a".."b", @col]) + T["sub", @col]"#),
        RowSpec::new("neg3").with_expr(r#"SUM(T["a".."b", @col]) + (-T["sub", @col])"#),
        RowSpec::new("neg4").with_expr(r#"SUM(T["a".."b", @col], -SUM(T["sub".."sub", @col]))"#),
        RowSpec::new("neg5")
            .with_expr(r#"SUM(T["a", @col], T["b", @col], T["c", @col] - T["sub", @col])"#),
        RowSpec::new("neg6")
            .with_expr(r#"SUM((T["a", @col] + T["sub", @col]) / 2, T["other", @col])"#),
        RowSpec::new("neg7")
            .with_expr(r#"SUM(T["a".."b", @col]) + IF(TRUE, SUM(T["sub".."c", @col]), 0)"#),
    ];

    // Negative control 8: mixed SUM + (...) accounting addback
    let mut addback = TableSpec::new("Addback", "Mixed Accounting Addback");
    addback.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    addback.rows = vec![
        RowSpec::new("ebitda").with_cell("c1", 100.0),
        RowSpec::new("da").with_cell("c1", 10.0),
        RowSpec::new("interest").with_cell("c1", 5.0),
        RowSpec::new("tax").with_cell("c1", 20.0),
        RowSpec::new("net_income")
            .with_style(Some(SemanticStyle::Subtotal))
            .with_expr(
                r#"(Addback["ebitda", @col] - Addback["da", @col] - Addback["interest", @col]) - Addback["tax", @col]"#,
            ),
        RowSpec::new("cf_mixed").with_expr(
            r#"SUM(Addback["net_income", @col], Addback["tax", @col]) + (Addback["interest", @col] + Addback["da", @col])"#,
        ),
    ];

    let manifest = simple_manifest("MixedSumDoubleCount", "Main", &["T", "Addback"]);
    let compiled = Compiler::compile(&manifest, &[tbl, addback]).unwrap();

    let diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::SubtotalDoubleCount]),
            ..Default::default()
        })
        .unwrap();

    let coords: Vec<CellId> = diags
        .iter()
        .map(|d| d.coordinate.clone().unwrap())
        .collect();
    assert_eq!(
        coords,
        vec![
            CellId::new("T", "bad1", "c1"),
            CellId::new("T", "bad1_rev", "c1"),
            CellId::new("T", "bad2", "c1"),
            CellId::new("T", "bad3", "c1"),
            CellId::new("T", "bad4", "c1"),
            CellId::new("T", "bad5", "c1"),
            CellId::new("T", "bad6", "c1"),
            CellId::new("T", "bad7", "c1"),
        ],
        "unexpected SUBTOTAL_DOUBLE_COUNT diagnostics: {diags:?}"
    );
    for d in &diags {
        assert_eq!(d.severity, DiagnosticSeverity::Warning);
        assert!(
            d.message.contains(r#"T["sub", "c1"]"#),
            "expected diagnostic to cite T[\"sub\", \"c1\"], got: {}",
            d.message
        );
    }
}

#[test]
fn test_check_report_markdown_code_span_fencing_and_newline_targets() {
    use f8_core::compiler::compiled::{CheckItem, CheckReport};

    let mut t1 = TableSpec::new("T", "Backtick And Newline Table");
    t1.subtitles = vec![
        "This subtitle is intentionally very wide to trigger SUBTITLE_OVERFLOW on a backtick sheet"
            .to_string(),
    ];
    t1.columns = vec![ColumnSpec::new("c\r\n1").with_header("Val")];
    t1.rows = vec![
        RowSpec::new("rev\n1")
            .with_cell("c\r\n1", CellInput::formula(r#"IF("`" = "`", 1 / 0, 0)"#)),
    ];

    let mut t2 = TableSpec::new("T2", "Leading Backtick Table");
    t2.subtitles = vec![
        "Another intentionally very wide subtitle to trigger SUBTITLE_OVERFLOW on leading backtick sheet"
            .to_string(),
    ];
    t2.columns = vec![ColumnSpec::new("v").with_header("V")];
    t2.rows = vec![RowSpec::new("r1").with_cell("v", 1.0)];

    let manifest = ProjectManifest {
        model_name: "CheckMarkdownFencing".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![
            SheetSpec {
                name: "P&L `24".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("T")]),
            },
            SheetSpec {
                name: "`24".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: SheetLayoutSpec::Auto,
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("T2")]),
            },
        ],
    };

    let compiled = Compiler::compile(&manifest, &[t1, t2]).unwrap();
    let report = compiled.check(&CheckOptions::default()).unwrap();

    let rt_item = report
        .items
        .iter()
        .find(|i| i.code == DiagnosticCode::RuntimeError)
        .unwrap();
    // Raw affected_targets must keep unnormalized newline characters intact.
    assert_eq!(rt_item.affected_targets, vec!["T[\"rev\n1\", \"c\r\n1\"]"]);

    for syntax in [
        ActionSyntax::Rust,
        ActionSyntax::Python,
        ActionSyntax::TypeScript,
    ] {
        let md = report.to_markdown(syntax);
        let bullets: Vec<&str> = md.lines().filter(|l| l.starts_with("- [")).collect();
        // Exactly 2 diagnostic items (RUNTIME_ERROR and SUBTITLE_OVERFLOW) and zero split lines.
        assert_eq!(
            bullets.len(),
            2,
            "expected 2 single-line bullets for {syntax:?}, got:\n{md}"
        );
        assert_eq!(
            md.lines().count(),
            4,
            "newlines in targets must not split markdown lines ({syntax:?}):\n{md}"
        );
        assert!(
            bullets[0].contains(r#"`T["rev 1", "c 1"]`"#),
            "expected newline-normalized target code span ({syntax:?}): {}",
            bullets[0]
        );
        // Layout next_action contains sheet names `P&L `24` and `` `24 `` -> double-backtick fence!
        assert!(
            bullets[1].contains("next: ``"),
            "expected variable-length backtick fence on next_action ({syntax:?}): {}",
            bullets[1]
        );
        assert!(
            bullets[1].contains("P&L `24") && bullets[1].contains("`24"),
            "expected sheet names in next_action ({syntax:?}): {}",
            bullets[1]
        );
    }

    // Synthetic CheckReport verifying newline normalization, paired spaces, and multi-backtick targets
    let synthetic = CheckReport {
        status: CheckStatus::Warnings,
        error_count: 0,
        root_error_count: 0,
        warning_count: 4,
        items: vec![CheckItem {
            code: DiagnosticCode::PrintLowScale,
            severity: DiagnosticSeverity::Warning,
            count: 4,
            root_count: None,
            affected_targets: vec![
                "Line1\r\nLine2".to_string(),
                "`tick`".to_string(),
                "a``b".to_string(),
                " rev ".to_string(),
            ],
            truncated_count: 0,
            next_action: NextAction::Layout {
                sheets: vec![SheetId::from("P&L `24"), SheetId::from("`edge`")],
            },
        }],
    };
    assert_eq!(synthetic.items[0].affected_targets[0], "Line1\r\nLine2");

    let py_md = synthetic.to_markdown(ActionSyntax::Python);
    assert_eq!(py_md.lines().count(), 3);
    assert_eq!(
        py_md.lines().nth(2).unwrap(),
        r#"- [warning] `PRINT_LOW_SCALE` x4: `Line1 Line2`, `` `tick` ``, ```a``b```, `  rev  ` | next: ``model.to_markdown("layout", sheets=["P&L `24", "`edge`"])``"#
    );

    let ts_md = synthetic.to_markdown(ActionSyntax::TypeScript);
    assert_eq!(
        ts_md.lines().nth(2).unwrap(),
        r#"- [warning] `PRINT_LOW_SCALE` x4: `Line1 Line2`, `` `tick` ``, ```a``b```, `  rev  ` | next: ``model.toMarkdown("layout", { sheets: ["P&L `24", "`edge`"] })``"#
    );

    let rs_md = synthetic.to_markdown(ActionSyntax::Rust);
    assert_eq!(
        rs_md.lines().nth(2).unwrap(),
        r#"- [warning] `PRINT_LOW_SCALE` x4: `Line1 Line2`, `` `tick` ``, ```a``b```, `  rev  ` | next: ``model.to_markdown(&ModelMarkdownOptions { detail: ModelMarkdownDetail::Layout, sheets: Some(vec![SheetId::from("P&L `24"), SheetId::from("`edge`")]), ..Default::default() })``"#
    );
}
