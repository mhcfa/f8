//! Integration tests for Tier-1 Hard Compiler Safety (Scenarios 1–7).

use std::sync::Arc;

use indexmap::IndexMap;

use f8_core::compiler::error::{CompilerError, ErrorDiagnostic};
use f8_core::compiler::eval::EvalError;
use f8_core::compiler::ir::error::IrError;
use f8_core::compiler::ir::id::CellId;
use f8_core::compiler::ir::symbol::TableMetadata;
use f8_core::compiler::lowering::{FormulaLowerer, LoweringError, MAX_EXCEL_FORMULA_UTF16};
use f8_core::compiler::{Compiler, EmissionOptions};
use f8_core::expr::ast::{
    BinaryOp, CallArg, ColSelector, Expr, Literal, RowEndpoint, RowSelector, TableRef,
    TableSelector,
};
use f8_core::functions::financial::NpvFunction;
use f8_core::functions::{
    EvalContext, ExcelFunction, FunctionArg, FunctionCategory, FunctionError, FunctionRegistry,
    MAX_EXCEL_FORMULA_NESTING, MAX_EXCEL_FUNCTION_ARGS, ParamKind, ParamType, ParameterDef,
};
use f8_core::model::conditional_format::{
    CellComparisonOp, ConditionalFormatRule, ConditionalFormatSpec, DiscreteFormatStyle,
    ScaleAnchor, ScaleDirection, SemanticTone, ThresholdValue, ToneStyleMode,
};
use f8_core::model::error::ModelError;
use f8_core::model::id::{ColId, RowId, SheetId, TableId};
use f8_core::model::manifest::{ProjectManifest, SheetSpec};
use f8_core::model::table::{
    CellInput, ColumnSpec, DetailedCellInput, MAX_EXCEL_CELL_STRING_UTF16, MAX_EXCEL_NOTE_UTF16,
    RowSpec, SectionHeaderRowSpec, TableSpec, ValueLiteral,
};
use f8_core::model::theme::ThemeSpec;
use f8_core::value::{CellValue, ValueType};

fn must<T, E: std::fmt::Debug>(res: Result<T, E>, ctx: &str) -> T {
    match res {
        Ok(v) => v,
        Err(e) => panic!("{ctx}: {e:?}"),
    }
}

fn must_err<T: std::fmt::Debug, E>(res: Result<T, E>, ctx: &str) -> E {
    match res {
        Ok(v) => panic!("{ctx}: expected Err, got Ok({v:?})"),
        Err(e) => e,
    }
}

fn single_table_manifest(table_id: &str) -> ProjectManifest {
    ProjectManifest {
        model_name: "Tier1Safety".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![SheetSpec {
            name: "Sheet1".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: true,
            layout: Default::default(),
            print: None,
            bands: SheetSpec::stacked_bands([TableId::from(table_id)]),
        }],
    }
}

fn minimal_table(id: &str) -> TableSpec {
    let mut table = TableSpec::new(id, "Title");
    table.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    table.rows = vec![RowSpec::new("r1").with_cell("c1", 1.0)];
    table
}

// ============================================================================
// Scenario 1: Degenerate tables rejected at Pass 1 & IR
// ============================================================================

#[test]
fn test_scenario_1_degenerate_tables_rejected_and_valid_tables_accepted() {
    // Zero data columns (gutter-only)
    let mut gutter_col_table = TableSpec::new("GutterCols", "Gutter Cols");
    gutter_col_table.columns = vec![ColumnSpec::gutter()];
    gutter_col_table.rows = vec![RowSpec::new("r1")];

    let val_err = must_err(gutter_col_table.validate(), "gutter-only columns validate");
    assert!(matches!(
        &val_err,
        ModelError::EmptyColumns { table } if table.as_str() == "GutterCols"
    ));
    assert!(val_err.to_string().contains("no data columns"));

    let manifest = single_table_manifest("GutterCols");
    let comp_err = must_err(
        Compiler::compile(&manifest, &[gutter_col_table.clone()]),
        "gutter-only columns compile",
    );
    assert!(matches!(
        &comp_err,
        CompilerError::Model(ModelError::EmptyColumns { table }) if table.as_str() == "GutterCols"
    ));
    assert!(matches!(
        comp_err.diagnostic(),
        ErrorDiagnostic::SpecificationError { table: Some(ref t), .. } if t == "GutterCols"
    ));

    let ir_err = must_err(
        TableMetadata::from_table_spec(SheetId::from("Sheet1"), &gutter_col_table),
        "gutter-only columns IR metadata",
    );
    assert!(matches!(
        &ir_err,
        IrError::EmptyTable { table } if table.as_str() == "GutterCols"
    ));
    assert!(ir_err.to_string().contains("no data columns or rows"));

    // Zero data rows (section-header + gutter only)
    let mut no_data_rows_table = TableSpec::new("NoDataRows", "No Data Rows");
    no_data_rows_table.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    no_data_rows_table.rows = vec![RowSpec::section_header("S"), RowSpec::gutter()];

    let val_err = must_err(no_data_rows_table.validate(), "no data rows validate");
    assert!(matches!(
        &val_err,
        ModelError::EmptyRows { table } if table.as_str() == "NoDataRows"
    ));
    assert!(val_err.to_string().contains("no data rows"));

    let manifest = single_table_manifest("NoDataRows");
    let comp_err = must_err(
        Compiler::compile(&manifest, &[no_data_rows_table.clone()]),
        "no data rows compile",
    );
    assert!(matches!(
        &comp_err,
        CompilerError::Model(ModelError::EmptyRows { table }) if table.as_str() == "NoDataRows"
    ));
    assert!(matches!(
        comp_err.diagnostic(),
        ErrorDiagnostic::SpecificationError { table: Some(ref t), .. } if t == "NoDataRows"
    ));

    let ir_err = must_err(
        TableMetadata::from_table_spec(SheetId::from("Sheet1"), &no_data_rows_table),
        "no data rows IR metadata",
    );
    assert!(matches!(
        &ir_err,
        IrError::EmptyTable { table } if table.as_str() == "NoDataRows"
    ));

    // Valid table with gutters + section headers + >= 1 Data col and >= 1 Data row succeeds
    let mut valid_with_chrome = TableSpec::new("ValidChrome", "Valid Chrome");
    valid_with_chrome.columns = vec![
        ColumnSpec::gutter(),
        ColumnSpec::new("c1").with_header("C1"),
        ColumnSpec::gutter(),
    ];
    valid_with_chrome.rows = vec![
        RowSpec::section_header("Section"),
        RowSpec::gutter(),
        RowSpec::new("r1").with_cell("c1", 42.0),
    ];
    let compiled = must(
        Compiler::compile(&single_table_manifest("ValidChrome"), &[valid_with_chrome]),
        "valid table with gutters and section header",
    );
    must(
        compiled.emit_workbook(&EmissionOptions::default()),
        "emit valid chrome workbook",
    );

    // Valid descriptor-only table (>= 1 Data descriptor col and >= 1 Data row) succeeds
    let mut desc_only = TableSpec::new("DescOnly", "Descriptor Only");
    desc_only.columns = vec![ColumnSpec::descriptor("label", "Label")];
    desc_only.rows = vec![RowSpec::new("r1").with_cell("label", "Hello")];
    let compiled_desc = must(
        Compiler::compile(&single_table_manifest("DescOnly"), &[desc_only]),
        "valid descriptor-only table",
    );
    must(
        compiled_desc.emit_workbook(&EmissionOptions::default()),
        "emit descriptor-only workbook",
    );
}

// ============================================================================
// Scenario 2: Static emitted strings and notes bounded at Pass 1
// ============================================================================

#[test]
fn test_scenario_2_static_strings_and_notes_utf16_bounds() {
    assert_eq!(MAX_EXCEL_CELL_STRING_UTF16, 32_767);
    assert_eq!(MAX_EXCEL_NOTE_UTF16, 32_713);

    let max_str = "a".repeat(MAX_EXCEL_CELL_STRING_UTF16);
    let max_str_surrogate = format!("{}a", "\u{1F600}".repeat(16_383));
    assert_eq!(max_str_surrogate.encode_utf16().count(), 32_767);

    let max_note = "n".repeat(MAX_EXCEL_NOTE_UTF16);
    let max_note_surrogate = format!("{}n", "\u{1F600}".repeat(16_356));
    assert_eq!(max_note_surrogate.encode_utf16().count(), 32_713);

    // At-boundary table with every string field at 32,767 UTF-16 and every note at 32,713 UTF-16
    let mut max_table =
        TableSpec::new("MaxStrings", max_str_surrogate.clone()).with_subtitle(max_str.clone());
    max_table.columns = vec![
        ColumnSpec::descriptor("label", max_str.clone()).with_group(max_str_surrogate.clone()),
        ColumnSpec::new("c1").with_header(max_str_surrogate.clone()),
    ];
    max_table.rows = vec![
        RowSpec::SectionHeader(
            SectionHeaderRowSpec::new(max_str.clone()).with_note(max_note_surrogate.clone()),
        ),
        RowSpec::new("r1")
            .with_cell("label", CellInput::string(max_str_surrogate.clone()))
            .with_cell(
                "c1",
                CellInput::Detailed(DetailedCellInput {
                    value: Some(ValueLiteral::String(max_str.clone())),
                    note: Some(max_note.clone()),
                    ..Default::default()
                }),
            ),
    ];

    let compiled = must(
        Compiler::compile(&single_table_manifest("MaxStrings"), &[max_table]),
        "compile exact-boundary strings and notes",
    );
    must(
        compiled.emit_workbook(&EmissionOptions::default()),
        "emit exact-boundary strings and notes without XlsxError",
    );

    // Over-boundary checks (ASCII max+1 and surrogate-pair max+1) across all 8 fields
    let over_str_ascii = "a".repeat(MAX_EXCEL_CELL_STRING_UTF16 + 1);
    let over_str_emoji = "\u{1F600}".repeat(16_384); // 32,768 UTF-16
    assert_eq!(over_str_emoji.encode_utf16().count(), 32_768);

    let over_note_ascii = "n".repeat(MAX_EXCEL_NOTE_UTF16 + 1);
    let over_note_emoji = "\u{1F600}".repeat(16_357); // 32,714 UTF-16
    assert_eq!(over_note_emoji.encode_utf16().count(), 32_714);

    for bad_str in [&over_str_ascii, &over_str_emoji] {
        // 1. table.title
        let mut t = minimal_table("T");
        t.title = bad_str.clone();
        let err = must_err(t.validate(), "overlong title");
        assert!(matches!(
            &err,
            ModelError::StringTooLong {
                table,
                utf16_len: 32_768,
                max: 32_767,
                ..
            } if table.as_str() == "T"
        ));

        // 2. table.subtitles
        let t = minimal_table("T").with_subtitle(bad_str.clone());
        let err = must_err(t.validate(), "overlong subtitle");
        assert!(matches!(
            &err,
            ModelError::StringTooLong {
                utf16_len: 32_768,
                max: 32_767,
                ..
            }
        ));

        // 3. col.group
        let mut t = minimal_table("T");
        t.columns = vec![ColumnSpec::new("c1").with_group(bad_str.clone())];
        let err = must_err(t.validate(), "overlong col.group");
        assert!(matches!(
            &err,
            ModelError::StringTooLong {
                utf16_len: 32_768,
                max: 32_767,
                ..
            }
        ));

        // 4. col.headers
        let mut t = minimal_table("T");
        t.columns = vec![ColumnSpec::new("c1").with_header(bad_str.clone())];
        let err = must_err(t.validate(), "overlong col.headers");
        assert!(matches!(
            &err,
            ModelError::StringTooLong {
                utf16_len: 32_768,
                max: 32_767,
                ..
            }
        ));

        // 5. section_header.title (must use index-based context, never interpolate sh.title)
        let mut t = minimal_table("T");
        t.rows.insert(0, RowSpec::section_header(bad_str.clone()));
        let err = must_err(t.validate(), "overlong section_header.title");
        let ModelError::StringTooLong {
            context,
            utf16_len,
            max,
            ..
        } = &err
        else {
            panic!("expected StringTooLong, got {err:?}");
        };
        assert_eq!(*utf16_len, 32_768);
        assert_eq!(*max, 32_767);
        assert!(
            context.contains("section header #0"),
            "expected index-based context, got: {context}"
        );
        assert!(
            context.len() < 128 && err.to_string().len() < 256,
            "section header title must not be interpolated into error"
        );

        // 6. ValueLiteral::String cell (literal & detailed)
        let mut t = minimal_table("T");
        t.rows = vec![RowSpec::new("r1").with_cell("c1", CellInput::string(bad_str.clone()))];
        let comp_err = must_err(
            Compiler::compile(&single_table_manifest("T"), &[t]),
            "overlong literal cell compile",
        );
        assert!(matches!(
            &comp_err,
            CompilerError::Model(ModelError::StringTooLong {
                utf16_len: 32_768,
                max: 32_767,
                ..
            })
        ));
        assert!(matches!(
            comp_err.diagnostic(),
            ErrorDiagnostic::SpecificationError { table: Some(ref tbl), .. } if tbl == "T"
        ));
    }

    for bad_note in [&over_note_ascii, &over_note_emoji] {
        // 7. DetailedCellInput.note
        let mut t = minimal_table("T");
        t.rows = vec![RowSpec::new("r1").with_cell(
            "c1",
            CellInput::Detailed(DetailedCellInput {
                value: Some(ValueLiteral::Number(1.0)),
                note: Some(bad_note.clone()),
                ..Default::default()
            }),
        )];
        let err = must_err(t.validate(), "overlong cell note");
        assert!(matches!(
            &err,
            ModelError::StringTooLong {
                utf16_len: 32_714,
                max: 32_713,
                ..
            }
        ));

        // 8. SectionHeaderRowSpec.note
        let mut t = minimal_table("T");
        t.rows.insert(
            0,
            RowSpec::SectionHeader(SectionHeaderRowSpec::new("Sec").with_note(bad_note.clone())),
        );
        let err = must_err(t.validate(), "overlong section_header.note");
        assert!(matches!(
            &err,
            ModelError::StringTooLong {
                context,
                utf16_len: 32_714,
                max: 32_713,
                ..
            } if context.contains("section header #0")
        ));
    }
}

// ============================================================================
// Scenario 3: Unreachable / shadowed CellCompare conditional format rules
// ============================================================================

fn num_cf(
    rows: &[&str],
    cols: &[&str],
    op: CellComparisonOp,
    value: f64,
    mode: ToneStyleMode,
    stop_if_true: bool,
) -> ConditionalFormatSpec {
    ConditionalFormatSpec {
        rows: rows.iter().map(|r| RowId::from(*r)).collect(),
        cols: cols.iter().map(|c| ColId::from(*c)).collect(),
        rule: ConditionalFormatRule::CellCompare {
            op,
            value: ThresholdValue::Number { value },
            style: DiscreteFormatStyle {
                tone: SemanticTone::Positive,
                mode,
            },
            stop_if_true,
        },
    }
}

fn text_cf(
    rows: &[&str],
    cols: &[&str],
    op: CellComparisonOp,
    value: &str,
    mode: ToneStyleMode,
    stop_if_true: bool,
) -> ConditionalFormatSpec {
    ConditionalFormatSpec {
        rows: rows.iter().map(|r| RowId::from(*r)).collect(),
        cols: cols.iter().map(|c| ColId::from(*c)).collect(),
        rule: ConditionalFormatRule::CellCompare {
            op,
            value: ThresholdValue::Text {
                value: value.to_string(),
            },
            style: DiscreteFormatStyle {
                tone: SemanticTone::Warning,
                mode,
            },
            stop_if_true,
        },
    }
}

fn cf_table_num(rules: Vec<ConditionalFormatSpec>) -> TableSpec {
    let mut t = TableSpec::new("CFNum", "CF Num");
    t.columns = vec![
        ColumnSpec::new("c1").with_header("C1"),
        ColumnSpec::new("c2").with_header("C2"),
    ];
    t.rows = vec![
        RowSpec::new("r1").with_cell("c1", 1.0).with_cell("c2", 2.0),
        RowSpec::new("r2").with_cell("c1", 3.0).with_cell("c2", 4.0),
        RowSpec::new("r3").with_cell("c1", 5.0).with_cell("c2", 6.0),
    ];
    t.conditional_formats = rules;
    t
}

fn cf_table_text(rules: Vec<ConditionalFormatSpec>) -> TableSpec {
    let mut t = TableSpec::new("CFText", "CF Text");
    t.columns = vec![ColumnSpec::new("s").with_header("Status")];
    t.rows = vec![
        RowSpec::new("r1").with_cell("s", "PASS"),
        RowSpec::new("r2").with_cell("s", "FAIL"),
    ];
    t.conditional_formats = rules;
    t
}

#[test]
fn test_scenario_3_cell_compare_shadowing_numeric_text_and_non_shadowing() {
    use CellComparisonOp::*;
    use ToneStyleMode::*;

    let assert_shadowed = |table: TableSpec, exp_idx: usize, exp_by: &[usize]| {
        let err = must_err(table.validate(), "expected shadowed CF rule");
        let ModelError::ShadowedConditionalFormatRule {
            rule_index,
            shadowed_by,
            ..
        } = &err
        else {
            panic!("expected ShadowedConditionalFormatRule, got {err:?}");
        };
        assert_eq!(*rule_index, exp_idx, "rule_index mismatch: {err}");
        assert_eq!(
            shadowed_by.as_slice(),
            exp_by,
            "shadowed_by mismatch: {err}"
        );
        let comp_err = must_err(
            Compiler::compile(&single_table_manifest(table.id.as_str()), &[table]),
            "compile shadowed CF",
        );
        assert!(matches!(
            comp_err.diagnostic(),
            ErrorDiagnostic::SpecificationError { table: Some(_), .. }
        ));
    };

    // --- Numeric shadowing cases ---
    // 1. Direct subsumption: > 0 before > 10
    assert_shadowed(
        cf_table_num(vec![
            num_cf(&["r1"], &["c1"], GreaterThan, 0.0, FillAndText, false),
            num_cf(&["r1"], &["c1"], GreaterThan, 10.0, FillAndText, false),
        ]),
        1,
        &[0],
    );

    // 2. Exact duplicate
    assert_shadowed(
        cf_table_num(vec![
            num_cf(&["r1"], &["c1"], Equal, 5.0, FillOnly, false),
            num_cf(&["r1"], &["c1"], Equal, 5.0, FillOnly, false),
        ]),
        1,
        &[0],
    );

    // 3. -0.0 / 0.0 equivalence
    assert_shadowed(
        cf_table_num(vec![
            num_cf(&["r1"], &["c1"], Equal, -0.0, FillAndText, false),
            num_cf(&["r1"], &["c1"], Equal, 0.0, FillAndText, false),
        ]),
        1,
        &[0],
    );

    // 4. Union subsumption: < 0 + >= 0 before = 5 (only rule #1 intersects = 5; rule #0 excluded!)
    assert_shadowed(
        cf_table_num(vec![
            num_cf(&["r1"], &["c1"], LessThan, 0.0, FillAndText, false),
            num_cf(
                &["r1"],
                &["c1"],
                GreaterThanOrEqual,
                0.0,
                FillAndText,
                false,
            ),
            num_cf(&["r1"], &["c1"], Equal, 5.0, FillAndText, false),
        ]),
        2,
        &[1],
    );

    // Union subsumption: < 0 + > 0 before <> 0 (both rules intersect <> 0)
    assert_shadowed(
        cf_table_num(vec![
            num_cf(&["r1"], &["c1"], LessThan, 0.0, FillAndText, false),
            num_cf(&["r1"], &["c1"], GreaterThan, 0.0, FillAndText, false),
            num_cf(&["r1"], &["c1"], NotEqual, 0.0, FillAndText, false),
        ]),
        2,
        &[0, 1],
    );

    // 5. Cross-channel stop_if_true: FillOnly > 0 (stop_if_true=true) before TextOnly > 10
    assert_shadowed(
        cf_table_num(vec![
            num_cf(&["r1"], &["c1"], GreaterThan, 0.0, FillOnly, true),
            num_cf(&["r1"], &["c1"], GreaterThan, 10.0, TextOnly, false),
        ]),
        1,
        &[0],
    );

    // 6. Multi-rule channel union: FillOnly > 0 + TextOnly > 0 before FillAndText > 10
    assert_shadowed(
        cf_table_num(vec![
            num_cf(&["r1"], &["c1"], GreaterThan, 0.0, FillOnly, false),
            num_cf(&["r1"], &["c1"], GreaterThan, 0.0, TextOnly, false),
            num_cf(&["r1"], &["c1"], GreaterThan, 10.0, FillAndText, false),
        ]),
        2,
        &[0, 1],
    );

    // 7. Multi-rule cell-set union: [r1] + [r2] before [r1, r2], with disjoint [r3] rule excluded
    assert_shadowed(
        cf_table_num(vec![
            num_cf(&["r3"], &["c1"], GreaterThan, 0.0, FillAndText, false), // disjoint row -> excluded
            num_cf(&["r1"], &["c1"], GreaterThan, 0.0, FillAndText, false),
            num_cf(&["r2"], &["c1"], GreaterThan, 0.0, FillAndText, false),
            num_cf(
                &["r1", "r2"],
                &["c1"],
                GreaterThan,
                10.0,
                FillAndText,
                false,
            ),
        ]),
        3,
        &[1, 2],
    );

    // --- Text shadowing cases (Unicode case-insensitive to_lowercase()) ---
    // 1. = "PASS" before = "pass"
    assert_shadowed(
        cf_table_text(vec![
            text_cf(&["r1"], &["s"], Equal, "PASS", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "pass", FillAndText, false),
        ]),
        1,
        &[0],
    );

    // 2. = "É" before = "é"
    assert_shadowed(
        cf_table_text(vec![
            text_cf(&["r1"], &["s"], Equal, "\u{00C9}", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "\u{00E9}", FillAndText, false),
        ]),
        1,
        &[0],
    );

    // 3. <> "PASS" before = "FAIL"
    assert_shadowed(
        cf_table_text(vec![
            text_cf(&["r1"], &["s"], NotEqual, "PASS", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "FAIL", FillAndText, false),
        ]),
        1,
        &[0],
    );

    // 4. <> "A" + <> "B" before <> "C"
    assert_shadowed(
        cf_table_text(vec![
            text_cf(&["r1"], &["s"], NotEqual, "A", FillAndText, false),
            text_cf(&["r1"], &["s"], NotEqual, "B", FillAndText, false),
            text_cf(&["r1"], &["s"], NotEqual, "C", FillAndText, false),
        ]),
        2,
        &[0, 1],
    );

    // 5. <> "A" + = "a" before <> "A" (only rule #0 intersects <> "A"; rule #1 is disjoint)
    assert_shadowed(
        cf_table_text(vec![
            text_cf(&["r1"], &["s"], NotEqual, "A", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "a", FillAndText, false),
            text_cf(&["r1"], &["s"], NotEqual, "A", FillAndText, false),
        ]),
        2,
        &[0],
    );

    // <> "A" + = "a" before <> "B" (both rule #0 and rule #1 intersect <> "B")
    assert_shadowed(
        cf_table_text(vec![
            text_cf(&["r1"], &["s"], NotEqual, "A", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "a", FillAndText, false),
            text_cf(&["r1"], &["s"], NotEqual, "B", FillAndText, false),
        ]),
        2,
        &[0, 1],
    );

    // --- Non-shadowed cases (all must succeed!) ---
    // 1. Unicode <> "É" before = "é" (reachable on "é" in Excel)
    let unicode_ok = cf_table_text(vec![
        text_cf(&["r1"], &["s"], NotEqual, "\u{00C9}", FillAndText, false),
        text_cf(&["r1"], &["s"], Equal, "\u{00E9}", FillAndText, false),
    ]);
    must(
        Compiler::compile(&single_table_manifest("CFText"), &[unicode_ok]),
        "Unicode NotEqual(É) before Equal(é) must succeed",
    );

    // 2. Partial cell overlap: [r1] before [r1, r2]
    let partial_cells = cf_table_num(vec![
        num_cf(&["r1"], &["c1"], GreaterThan, 0.0, FillAndText, false),
        num_cf(
            &["r1", "r2"],
            &["c1"],
            GreaterThan,
            10.0,
            FillAndText,
            false,
        ),
    ]);
    must(
        Compiler::compile(&single_table_manifest("CFNum"), &[partial_cells]),
        "partial cell overlap must succeed",
    );

    // 3. Uncovered style channel: FillOnly (stop_if_true=false) before FillAndText and TextOnly
    let uncovered_channel = cf_table_num(vec![
        num_cf(&["r1"], &["c1"], GreaterThan, 0.0, FillOnly, false),
        num_cf(&["r1"], &["c1"], GreaterThan, 10.0, FillAndText, false),
        num_cf(&["r2"], &["c1"], GreaterThan, 0.0, FillOnly, false),
        num_cf(&["r2"], &["c1"], GreaterThan, 10.0, TextOnly, false),
    ]);
    must(
        Compiler::compile(&single_table_manifest("CFNum"), &[uncovered_channel]),
        "uncovered channel must succeed",
    );

    // 4. Boundary gap: < 0 + > 0 before >= 0 (reachable at 0.0)
    let boundary_gap = cf_table_num(vec![
        num_cf(&["r1"], &["c1"], LessThan, 0.0, FillAndText, false),
        num_cf(&["r1"], &["c1"], GreaterThan, 0.0, FillAndText, false),
        num_cf(
            &["r1"],
            &["c1"],
            GreaterThanOrEqual,
            0.0,
            FillAndText,
            false,
        ),
    ]);
    must(
        Compiler::compile(&single_table_manifest("CFNum"), &[boundary_gap]),
        "boundary gap at 0 must succeed",
    );

    // 5. TwoColorScale and ThreeColorScale preceding CellCompare never shadow it
    let scale_then_compare = cf_table_num(vec![
        ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Lowest,
                max: ScaleAnchor::Highest,
            },
        },
        ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::ThreeColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Lowest,
                mid: ScaleAnchor::Percentile { value: 50.0 },
                max: ScaleAnchor::Highest,
            },
        },
        num_cf(&["r1"], &["c1"], GreaterThan, 0.0, FillAndText, false),
    ]);
    must(
        Compiler::compile(&single_table_manifest("CFNum"), &[scale_then_compare]),
        "color scales must not shadow CellCompare",
    );
}

// ============================================================================
// Scenario 4: Direct duplicate cell references in multiplicity-sensitive aggregations
// ============================================================================

fn agg_test_table(formula: &str, target_row: &str) -> TableSpec {
    let mut t = TableSpec::new("T", "Agg");
    t.columns = vec![
        ColumnSpec::descriptor("desc", "Desc"),
        ColumnSpec::new("c1").with_header("C1"),
    ];
    t.rows = vec![
        RowSpec::new("r1")
            .with_cell("desc", "R1")
            .with_cell("c1", 10.0),
        RowSpec::new("r2").with_cell("desc", "R2").with_cell(
            "c1",
            if target_row == "r2" {
                CellInput::formula(formula)
            } else {
                CellInput::number(20.0)
            },
        ),
        RowSpec::new("r3")
            .with_cell("desc", "R3")
            .with_cell("c1", 30.0),
        RowSpec::new("r4")
            .with_cell("desc", "R4")
            .with_cell("c1", 40.0),
        RowSpec::new("b1")
            .with_cell("desc", "B1")
            .with_cell("c1", true),
    ];
    if target_row == "out" {
        t.rows.push(
            RowSpec::new("out")
                .with_cell("desc", "Out")
                .with_cell("c1", CellInput::formula(formula)),
        );
    }
    t
}

#[test]
fn test_scenario_4_duplicate_aggregation_references() {
    let rejected_cases: &[(&str, &str, &str, &str)] = &[
        (r#"SUM(T["r1", @col], T["r1", @col])"#, "out", "SUM", "r1"),
        (
            r#"SUM(T["r1".."r3", @col], T["r2".."r4", @col])"#,
            "out",
            "SUM",
            "r2",
        ),
        (
            r#"AVERAGE(T["r1".."r3", @col], T["r2", @col])"#,
            "out",
            "AVERAGE",
            "r2",
        ),
        (
            r#"COUNT(T["r1".."r3", @col], T["r3", @col])"#,
            "out",
            "COUNT",
            "r3",
        ),
        (
            r#"MEDIAN(T["r1", @col], T["r1".."r2", @col])"#,
            "out",
            "MEDIAN",
            "r1",
        ),
        (
            r#"STDEV.S(T["r1".."r3", @col], T["r2".."r3", @col])"#,
            "out",
            "STDEV.S",
            "r2",
        ),
        // Dynamic-plus-static aliasing in row r2
        (
            r#"SUM(@table[row.prev, @col], T["r1", @col])"#,
            "r2",
            "SUM",
            "r1",
        ),
        // Dormant branch must still be rejected
        (
            r#"IF(FALSE, SUM(T["r1", @col], T["r1", @col]), 0)"#,
            "out",
            "SUM",
            "r1",
        ),
    ];

    for &(formula, target_row, exp_fn, exp_row) in rejected_cases {
        let table = agg_test_table(formula, target_row);
        let manifest = single_table_manifest("T");

        for err in [
            must_err(
                Compiler::compile(&manifest, std::slice::from_ref(&table)),
                formula,
            ),
            must_err(Compiler::evaluate(&manifest, &[table]), formula),
        ] {
            let CompilerError::Eval(EvalError::Function { source, .. }) = &err else {
                panic!("expected Eval(Function) for {formula}, got {err:?}");
            };
            let FunctionError::DuplicateAggregationReference {
                function,
                table,
                row,
                col,
            } = source.as_ref()
            else {
                panic!("expected DuplicateAggregationReference for {formula}, got {source:?}");
            };
            assert_eq!(*function, exp_fn, "formula: {formula}");
            assert_eq!(table.as_str(), "T", "formula: {formula}");
            assert_eq!(row.as_str(), exp_row, "formula: {formula}");
            assert_eq!(col.as_str(), "c1", "formula: {formula}");
            assert!(matches!(err.diagnostic(), ErrorDiagnostic::F8Error { .. }));
        }
    }

    // Precedence: descriptor column violation surfaces BEFORE duplicate-ref check
    let desc_dup = agg_test_table(r#"SUM(T["r1", "desc"], T["r1", "desc"])"#, "out");
    let err = must_err(
        Compiler::compile(&single_table_manifest("T"), &[desc_dup]),
        "descriptor before duplicate",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::Function { source, .. })
            if matches!(source.as_ref(), FunctionError::DescriptorReferenceNotAllowed { .. })
    ));

    // Permitted derived expressions & non-multiplicity-sensitive functions
    let allowed_formulas = [
        r#"SUM(T["r1", @col], T["r1", @col] * 0.5)"#,
        r#"SUM(T["r1", @col], -T["r1", @col])"#,
        r#"SUM(T["r1", @col], IF(TRUE, T["r1", @col], 0))"#,
        r#"MAX(T["r1", @col], T["r1", @col])"#,
        r#"MIN(T["r1", @col], T["r1", @col])"#,
        r#"SUMPRODUCT(T["r1".."r3", @col], T["r1".."r3", @col])"#,
        r#"NPV(0.1, T["r1", @col], T["r1", @col])"#,
        r#"AND(T["b1", @col], T["b1", @col])"#,
        r#"OR(T["b1", @col], T["b1", @col])"#,
    ];
    for formula in allowed_formulas {
        let table = agg_test_table(formula, "out");
        must(
            Compiler::compile(&single_table_manifest("T"), &[table]),
            formula,
        );
    }
}

// ============================================================================
// Scenario 5: Excel AST limits enforced in Pass 4a
// ============================================================================

fn nested_if_formula(depth: usize, leaf: &str) -> String {
    let mut s = leaf.to_string();
    for _ in 0..depth {
        s = format!("IF(TRUE, {s}, 0)");
    }
    s
}

#[test]
fn test_scenario_5_excel_ast_limits() {
    assert_eq!(MAX_EXCEL_FORMULA_NESTING, 64);
    assert_eq!(MAX_EXCEL_FUNCTION_ARGS, 255);

    let compile_formula = |formula: String| {
        let mut t = minimal_table("T");
        t.rows
            .push(RowSpec::new("f").with_cell("c1", CellInput::formula(formula)));
        Compiler::compile(&single_table_manifest("T"), &[t])
    };

    // --- Nesting depth ---
    must(
        compile_formula(nested_if_formula(64, "1")),
        "64 nested IFs must succeed",
    );
    must(
        compile_formula("SUM(ABS(1), ABS(2))".to_string()),
        "sibling calls must succeed",
    );
    let sum_100 = vec!["1"; 100].join(" + ");
    must(
        compile_formula(sum_100),
        "100-term binary sum has nesting depth 0 and must succeed",
    );

    // 65 nested IFs (active)
    let err = must_err(
        compile_formula(nested_if_formula(65, "1")),
        "65 nested IFs must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::Function { source, .. })
            if matches!(
                source.as_ref(),
                FunctionError::FormulaNestingTooDeep { depth: 65, max: 64 }
            )
    ));

    // 65 nested calls inside dormant branch
    let mut dormant_64_abs = "1".to_string();
    for _ in 0..64 {
        dormant_64_abs = format!("ABS({dormant_64_abs})");
    }
    let err = must_err(
        compile_formula(format!("IF(FALSE, {dormant_64_abs}, 0)")),
        "dormant depth 65 must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::Function { source, .. })
            if matches!(
                source.as_ref(),
                FunctionError::FormulaNestingTooDeep { depth: 65, max: 64 }
            )
    ));

    // Unknown/malformed call at depth 65 must fail with FormulaNestingTooDeep (before validate_call)
    let err = must_err(
        compile_formula(nested_if_formula(64, "UNKNOWNFUNC(1, 2, 3)")),
        "unknown call at depth 65 must fail with FormulaNestingTooDeep",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::Function { source, .. })
            if matches!(
                source.as_ref(),
                FunctionError::FormulaNestingTooDeep { depth: 65, max: 64 }
            )
    ));

    // --- Formula string literal UTF-16 limit ---
    let lit_255 = "a".repeat(255);
    must(
        compile_formula(format!("\"{lit_255}\"")),
        "255 ASCII formula string literal must succeed",
    );
    let lit_emoji_254 = "\u{1F600}".repeat(127);
    assert_eq!(lit_emoji_254.encode_utf16().count(), 254);
    must(
        compile_formula(format!("\"{lit_emoji_254}\"")),
        "127 emoji (254 UTF-16) formula string literal must succeed",
    );

    // Coordinate key > 255 chars is NOT a formula string literal and must succeed
    let long_row_id = "r".repeat(300);
    let mut long_id_table = TableSpec::new("T", "Long Row Id");
    long_id_table.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    long_id_table.rows = vec![
        RowSpec::new(long_row_id.clone()).with_cell("c1", 7.0),
        RowSpec::new("f").with_cell(
            "c1",
            CellInput::formula(format!(r#"T["{long_row_id}", "c1"] + 1"#)),
        ),
    ];
    must(
        Compiler::compile(&single_table_manifest("T"), &[long_id_table]),
        "300-char row coordinate key must succeed",
    );

    let lit_256 = "a".repeat(256);
    let err = must_err(
        compile_formula(format!("\"{lit_256}\"")),
        "256 ASCII formula string literal must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::Function { source, .. })
            if matches!(
                source.as_ref(),
                FunctionError::FormulaStringLiteralTooLong {
                    utf16_len: 256,
                    max: 255
                }
            )
    ));

    // Dormant branch string literal > 255
    let err = must_err(
        compile_formula(format!(r#"IF(FALSE, "{lit_256}", "ok")"#)),
        "dormant 256-char string literal must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::Function { source, .. })
            if matches!(
                source.as_ref(),
                FunctionError::FormulaStringLiteralTooLong {
                    utf16_len: 256,
                    max: 255
                }
            )
    ));

    // 128 surrogate-pair emoji = 256 UTF-16
    let lit_emoji_256 = "\u{1F600}".repeat(128);
    let err = must_err(
        compile_formula(format!("\"{lit_emoji_256}\"")),
        "128 emoji (256 UTF-16) formula string literal must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::Function { source, .. })
            if matches!(
                source.as_ref(),
                FunctionError::FormulaStringLiteralTooLong {
                    utf16_len: 256,
                    max: 255
                }
            )
    ));

    // --- Function argument count limit (255) ---
    let args_255 = vec!["1"; 255].join(", ");
    must(
        compile_formula(format!("SUM({args_255})")),
        "SUM with 255 args must succeed",
    );
    let choose_254_vals = vec!["1"; 254].join(", ");
    must(
        compile_formula(format!("CHOOSE(1, {choose_254_vals})")),
        "CHOOSE with 255 total args must succeed",
    );

    let args_256 = vec!["1"; 256].join(", ");
    let err = must_err(
        compile_formula(format!("SUM({args_256})")),
        "SUM with 256 args must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::Function { source, .. })
            if matches!(
                source.as_ref(),
                FunctionError::TooManyArguments {
                    function: "SUM",
                    expected: 255,
                    found: 256,
                }
            )
    ));

    let choose_255_vals = vec!["1"; 255].join(", ");
    let err = must_err(
        compile_formula(format!("CHOOSE(1, {choose_255_vals})")),
        "CHOOSE with 256 total args must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::Function { source, .. })
            if matches!(
                source.as_ref(),
                FunctionError::TooManyArguments {
                    function: "CHOOSE",
                    expected: 255,
                    found: 256,
                }
            )
    ));

    // Trait contract preserved: NpvFunction.max_args() remains None
    assert_eq!(NpvFunction.max_args(), None);
}

// ============================================================================
// Scenario 6: Evaluated and recomputed text bounded at 32,767 UTF-16
// ============================================================================

static REPEAT_X_PARAMS: &[ParameterDef] = &[ParameterDef::required(
    "count",
    "Number of times to repeat a character.",
    ParamKind::Scalar,
    ParamType::Number,
)];

#[derive(Debug)]
struct RepeatCharFunction {
    ch: char,
}

impl ExcelFunction for RepeatCharFunction {
    fn name(&self) -> &'static str {
        "REPEATX"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Information
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        REPEAT_X_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Text)
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let Some(first) = args.first() else {
            return Err(FunctionError::TooFewArguments {
                function: self.name(),
                expected: 1,
                found: 0,
            });
        };
        let count_val = first.eval_scalar(self.name(), "count", 1, ctx)?;
        let n = match count_val {
            CellValue::Number(n) if n >= 0.0 => n as usize,
            CellValue::Number(_)
            | CellValue::Text(_)
            | CellValue::Boolean(_)
            | CellValue::Empty
            | CellValue::Error(_) => 0,
        };
        Ok(CellValue::Text(std::iter::repeat_n(self.ch, n).collect()))
    }
}

#[test]
fn test_scenario_6_evaluated_and_recomputed_text_bounds() {
    let mut registry = FunctionRegistry::standard();
    registry.register(Arc::new(RepeatCharFunction { ch: 'x' }));

    // 1. Custom function returning 32,767 UTF-16 succeeds and emits cleanly
    let mut t_ok = TableSpec::new("T", "EvalText");
    t_ok.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    t_ok.rows = vec![
        RowSpec::new("len").with_cell("c1", 32_767.0),
        RowSpec::new("txt").with_cell("c1", CellInput::formula(r#"REPEATX(T["len", "c1"])"#)),
        RowSpec::new("lit").with_cell("c1", "short"),
    ];
    let manifest = single_table_manifest("T");
    let compiled = Arc::new(must(
        Compiler::compile_with_registry(&manifest, &[t_ok], &registry),
        "32,767 evaluated text must succeed",
    ));
    must(
        compiled.emit_workbook(&EmissionOptions::default()),
        "emit 32,767 evaluated text",
    );

    // 2. Custom function returning 32,768 UTF-16 fails at compile_with_registry
    let mut t_over = TableSpec::new("T", "EvalTextOver");
    t_over.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    t_over.rows = vec![RowSpec::new("txt").with_cell("c1", CellInput::formula("REPEATX(32768)"))];
    let err = must_err(
        Compiler::compile_with_registry(&manifest, &[t_over], &registry),
        "32,768 evaluated text must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::EvaluatedStringTooLong {
            utf16_len: 32_768,
            max: 32_767,
            ..
        })
    ));
    assert!(matches!(err.diagnostic(), ErrorDiagnostic::F8Error { .. }));

    // Surrogate-pair custom function returning 16,384 emoji (= 32,768 UTF-16) also fails
    let mut emoji_registry = FunctionRegistry::standard();
    emoji_registry.register(Arc::new(RepeatCharFunction { ch: '\u{1F600}' }));
    let mut t_emoji = TableSpec::new("T", "EvalEmoji");
    t_emoji.columns = vec![ColumnSpec::new("c1").with_header("C1")];
    t_emoji.rows = vec![RowSpec::new("txt").with_cell("c1", CellInput::formula("REPEATX(16384)"))];
    let err = must_err(
        Compiler::compile_with_registry(&manifest, &[t_emoji], &emoji_registry),
        "32,768 UTF-16 surrogate pair evaluated text must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::EvaluatedStringTooLong {
            utf16_len: 32_768,
            max: 32_767,
            ..
        })
    ));

    // 3. Recompute ValueLiteral::String override at 32,767 succeeds; 32,768 fails with ModelError::StringTooLong
    let mut ok_overrides = IndexMap::new();
    ok_overrides.insert(
        CellId::new("T", "lit", "c1"),
        ValueLiteral::String("z".repeat(32_767)),
    );
    must(
        compiled.recompute(&ok_overrides),
        "recompute 32,767 string override must succeed",
    );

    let mut bad_overrides = IndexMap::new();
    bad_overrides.insert(
        CellId::new("T", "lit", "c1"),
        ValueLiteral::String("\u{1F600}".repeat(16_384)),
    );
    let err = must_err(
        compiled.recompute(&bad_overrides),
        "recompute 32,768 string override must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Model(ModelError::StringTooLong {
            utf16_len: 32_768,
            max: 32_767,
            ..
        })
    ));
    assert!(matches!(
        err.diagnostic(),
        ErrorDiagnostic::SpecificationError { table: Some(ref tbl), .. } if tbl == "T"
    ));

    // 4. Recompute triggering custom function producing 32,768 UTF-16 fails with EvalError::EvaluatedStringTooLong
    let mut trigger_overrides = IndexMap::new();
    trigger_overrides.insert(
        CellId::new("T", "len", "c1"),
        ValueLiteral::Number(32_768.0),
    );
    let err = must_err(
        compiled.recompute_with_registry(&trigger_overrides, &registry),
        "recompute triggering 32,768 evaluated text must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Eval(EvalError::EvaluatedStringTooLong {
            utf16_len: 32_768,
            max: 32_767,
            ..
        })
    ));
}

// ============================================================================
// Scenario 7: Lowered formula length bounded at 8,192 UTF-16 including = and _xlfn.
// ============================================================================

/// Pads a numeric formula string with shallow `+ SUM(...)` chunks and small additive terms
/// to hit an exact lowered UTF-16 length (including leading `=`).
fn pad_numeric_formula_to_lowered_len(
    base_expr: &str,
    base_lowered_len: usize,
    target_lowered_len: usize,
) -> String {
    assert!(
        target_lowered_len >= base_lowered_len,
        "target {target_lowered_len} < base {base_lowered_len}"
    );
    let mut expr = base_expr.to_string();
    let mut rem = target_lowered_len - base_lowered_len;
    // Each 250-arg SUM of 10-digit integers lowers to "+SUM(1234567890,...)" = 5 + 250*10 + 249 + 1 = 2,755 chars.
    const CHUNK_ARGS: usize = 250;
    const CHUNK_COST: usize = 5 + CHUNK_ARGS * 10 + (CHUNK_ARGS - 1) + 1;
    let chunk_body = vec!["1234567890"; CHUNK_ARGS].join(", ");
    while rem >= CHUNK_COST + 2 {
        expr.push_str(" + SUM(");
        expr.push_str(&chunk_body);
        expr.push(')');
        rem -= CHUNK_COST;
    }
    // Single smaller SUM chunk for remaining >= 20 chars
    if rem >= 20 {
        let count = ((rem - 6) / 11).min(250);
        if count >= 1 {
            let cost = 5 + count * 10 + (count - 1) + 1;
            if rem >= cost + 2 || rem == cost {
                let body = vec!["1234567890"; count].join(", ");
                expr.push_str(" + SUM(");
                expr.push_str(&body);
                expr.push(')');
                rem -= cost;
            }
        }
    }
    while rem > 0 {
        if rem == 3 {
            expr.push_str(" + 10");
            rem -= 3;
        } else if rem == 1 {
            assert!(expr.ends_with('0') || expr.ends_with('1'));
            expr.push('0');
            rem -= 1;
        } else {
            expr.push_str(" + 1");
            rem -= 2;
        }
    }
    expr
}

/// Pads a numeric AST expression with shallow `+ SUM(...)` chunks and small additive terms
/// to hit an exact lowered UTF-16 length (including leading `=`).
fn pad_numeric_ast_to_lowered_len(
    base: Expr,
    base_lowered_len: usize,
    target_lowered_len: usize,
) -> Expr {
    assert!(
        target_lowered_len >= base_lowered_len,
        "target {target_lowered_len} < base {base_lowered_len}"
    );
    let mut expr = base;
    let mut rem = target_lowered_len - base_lowered_len;
    const CHUNK_ARGS: usize = 250;
    const CHUNK_COST: usize = 5 + CHUNK_ARGS * 10 + (CHUNK_ARGS - 1) + 1;
    while rem >= CHUNK_COST + 2 {
        let args = (0..CHUNK_ARGS)
            .map(|_| CallArg::Expr(Expr::Literal(Literal::Number(1_234_567_890.0))))
            .collect();
        expr = Expr::Binary {
            op: BinaryOp::Add,
            left: Box::new(expr),
            right: Box::new(Expr::FunctionCall {
                name: "SUM".to_string(),
                args,
            }),
        };
        rem -= CHUNK_COST;
    }
    if rem >= 20 {
        let count = ((rem - 6) / 11).min(250);
        if count >= 1 {
            let cost = 5 + count * 10 + (count - 1) + 1;
            if rem >= cost + 2 || rem == cost {
                let args = (0..count)
                    .map(|_| CallArg::Expr(Expr::Literal(Literal::Number(1_234_567_890.0))))
                    .collect();
                expr = Expr::Binary {
                    op: BinaryOp::Add,
                    left: Box::new(expr),
                    right: Box::new(Expr::FunctionCall {
                        name: "SUM".to_string(),
                        args,
                    }),
                };
                rem -= cost;
            }
        }
    }
    while rem >= 2 {
        let (val, cost) = if rem == 3 { (10.0, 3) } else { (1.0, 2) };
        expr = Expr::Binary {
            op: BinaryOp::Add,
            left: Box::new(expr),
            right: Box::new(Expr::Literal(Literal::Number(val))),
        };
        rem -= cost;
    }
    assert_eq!(rem, 0, "remaining padding must be 0");
    expr
}

#[test]
fn test_scenario_7_lowered_formula_length_with_xlfn_overhead() {
    assert_eq!(MAX_EXCEL_FORMULA_UTF16, 8_192);

    // Base model with an XLOOKUP call whose clean lowered string is `=XLOOKUP(1,$B$4:$B$5,$B$4:$B$5)`
    // Determine exact lowered length dynamically from a probe table.
    let make_xlookup_table = |formula: String| {
        let mut t = TableSpec::new("T", "LongFormula");
        t.columns = vec![ColumnSpec::new("c1").with_header("C1")];
        t.rows = vec![
            RowSpec::new("k1").with_cell("c1", 1.0),
            RowSpec::new("k2").with_cell("c1", 2.0),
            RowSpec::new("out").with_cell("c1", CellInput::formula(formula)),
        ];
        t
    };

    let base_dsl = r#"XLOOKUP(1, T["k1".."k2", "c1"], T["k1".."k2", "c1"])"#;
    let probe = must(
        Compiler::compile(
            &single_table_manifest("T"),
            &[make_xlookup_table(base_dsl.to_string())],
        ),
        "compile probe XLOOKUP",
    );
    let out_id = CellId::new("T", "out", "c1");
    let Some(base_lowered) = probe.lowered_map.get(&out_id) else {
        panic!("missing probe lowered formula");
    };
    assert!(!base_lowered.contains("_xlfn."));
    let base_len = base_lowered.encode_utf16().count();

    // 1. Exact boundary: clean = 8,186 + _xlfn.(6) = 8,192 -> compile & emit succeed; LoweredFormulaMap stays clean
    let exact_formula = pad_numeric_formula_to_lowered_len(base_dsl, base_len, 8_186);
    let compiled_exact = must(
        Compiler::compile(
            &single_table_manifest("T"),
            &[make_xlookup_table(exact_formula)],
        ),
        "exact 8,192 UTF-16 with _xlfn. must succeed",
    );
    let Some(exact_lowered) = compiled_exact.lowered_map.get(&out_id) else {
        panic!("missing exact lowered formula");
    };
    assert_eq!(exact_lowered.encode_utf16().count(), 8_186);
    assert!(!exact_lowered.contains("_xlfn."));
    must(
        compiled_exact.emit_workbook(&EmissionOptions::default()),
        "emit exact 8,192 formula",
    );

    // 2. Clean = 8,190 (<= 8,192), but emitted with _xlfn. (+6) = 8,196 (> 8,192) -> FormulaTooLong
    let over_formula = pad_numeric_formula_to_lowered_len(base_dsl, base_len, 8_190);
    let err = must_err(
        Compiler::compile(
            &single_table_manifest("T"),
            &[make_xlookup_table(over_formula)],
        ),
        "8,190 + _xlfn.(6) = 8,196 must fail",
    );
    assert!(matches!(
        &err,
        CompilerError::Lowering(LoweringError::FormulaTooLong {
            cell,
            utf16_len: 8_196,
            max: 8_192,
        }) if *cell == out_id
    ));
    assert!(matches!(err.diagnostic(), ErrorDiagnostic::F8Error { .. }));

    // 3. Programmatic lowercase "xlookup" AST via FormulaLowerer::lower_cell -> also counts +6 -> 8,196
    let range_ref = Expr::Reference(TableRef {
        table: TableSelector::Key(TableId::from("T")),
        row: RowSelector::Range(
            RowEndpoint::Key(RowId::from("k1")),
            RowEndpoint::Key(RowId::from("k2")),
        ),
        col: ColSelector::Key(ColId::from("c1")),
    });
    let lowercase_base = Expr::FunctionCall {
        name: "xlookup".to_string(),
        args: vec![
            CallArg::Expr(Expr::Literal(Literal::Number(1.0))),
            CallArg::Expr(range_ref.clone()),
            CallArg::Expr(range_ref),
        ],
    };
    let lowercase_ast = pad_numeric_ast_to_lowered_len(lowercase_base, base_len, 8_190);
    let lower_err = must_err(
        FormulaLowerer::lower_cell(
            &out_id,
            &lowercase_ast,
            &probe.symbol_table,
            &probe.layout_map,
        ),
        "programmatic lowercase xlookup > 8,192 must fail",
    );
    assert!(matches!(
        lower_err,
        LoweringError::FormulaTooLong {
            utf16_len: 8_196,
            max: 8_192,
            ..
        }
    ));

    // 4. Programmatic _xlfn._xlws. function ("filter", +12 overhead)
    let filter_base = Expr::FunctionCall {
        name: "filter".to_string(),
        args: vec![CallArg::Expr(Expr::Literal(Literal::Number(1.0)))],
    };
    let filter_base_str = must(
        FormulaLowerer::lower_cell(
            &out_id,
            &filter_base,
            &probe.symbol_table,
            &probe.layout_map,
        ),
        "lower short filter",
    );
    assert_eq!(filter_base_str, "=FILTER(1)"); // 10 UTF-16 chars
    let filter_ok = pad_numeric_ast_to_lowered_len(filter_base, 10, 8_180);
    let ok_filter_str = must(
        FormulaLowerer::lower_cell(&out_id, &filter_ok, &probe.symbol_table, &probe.layout_map),
        "FILTER at 8,180 + 12 = 8,192 must succeed",
    );
    assert_eq!(ok_filter_str.encode_utf16().count(), 8_180);

    // One more "+1" term -> clean = 8,182 + 12 = 8,194 -> FormulaTooLong
    let filter_over = Expr::Binary {
        op: BinaryOp::Add,
        left: Box::new(filter_ok),
        right: Box::new(Expr::Literal(Literal::Number(1.0))),
    };
    let err = must_err(
        FormulaLowerer::lower_cell(
            &out_id,
            &filter_over,
            &probe.symbol_table,
            &probe.layout_map,
        ),
        "FILTER at 8,182 + 12 = 8,194 must fail",
    );
    assert!(matches!(
        err,
        LoweringError::FormulaTooLong {
            utf16_len: 8_194,
            max: 8_192,
            ..
        }
    ));
}

#[test]
fn test_conditional_format_text_shadowing_simple_unicode_uppercase_folding() {
    use CellComparisonOp::{Equal, NotEqual};
    use ToneStyleMode::FillAndText;

    let assert_shadowed = |label: &str, rules: Vec<ConditionalFormatSpec>| {
        let table = cf_table_text(rules);
        let err = must_err(table.validate(), label);
        assert!(
            matches!(
                err,
                ModelError::ShadowedConditionalFormatRule {
                    rule_index: 1,
                    ref shadowed_by,
                    ..
                } if shadowed_by == &[0]
            ),
            "{label}: expected ShadowedConditionalFormatRule(#1 by [#0]), got {err:?}"
        );
    };

    let assert_valid = |label: &str, rules: Vec<ConditionalFormatSpec>| {
        let table = cf_table_text(rules);
        must(table.validate(), label);
    };

    // 1. Greek final/medial/uppercase sigma fold identically to Σ
    assert_shadowed(
        "Greek Equal ΟΣ before Equal Οσ",
        vec![
            text_cf(&["r1"], &["s"], Equal, "ΟΣ", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "Οσ", FillAndText, false),
        ],
    );
    assert_shadowed(
        "Greek Equal ΟΣ before Equal Ος (final sigma)",
        vec![
            text_cf(&["r1"], &["s"], Equal, "ΟΣ", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "Ος", FillAndText, false),
        ],
    );
    assert_shadowed(
        "Greek Equal Ος before Equal Οσ",
        vec![
            text_cf(&["r1"], &["s"], Equal, "Ος", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "Οσ", FillAndText, false),
        ],
    );
    assert_shadowed(
        "Greek NotEqual ΟΣ before NotEqual Οσ",
        vec![
            text_cf(&["r1"], &["s"], NotEqual, "ΟΣ", FillAndText, false),
            text_cf(&["r1"], &["s"], NotEqual, "Οσ", FillAndText, false),
        ],
    );
    // NotEqual("ΟΣ") does NOT shadow Equal("Οσ") because they are complementary predicates
    assert_valid(
        "Greek NotEqual ΟΣ before Equal Οσ must not shadow",
        vec![
            text_cf(&["r1"], &["s"], NotEqual, "ΟΣ", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "Οσ", FillAndText, false),
        ],
    );

    // 2. Multi-scalar expansions and Turkish İ / Kelvin sign must NOT falsely shadow
    assert_valid(
        "Turkish dotted capital I vs i + combining dot above",
        vec![
            text_cf(&["r1"], &["s"], Equal, "\u{0130}", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "i\u{0307}", FillAndText, false),
        ],
    );
    assert_valid(
        "German SS vs sharp s ß",
        vec![
            text_cf(&["r1"], &["s"], Equal, "SS", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "ß", FillAndText, false),
        ],
    );
    assert_valid(
        "Ligature FI vs ﬁ",
        vec![
            text_cf(&["r1"], &["s"], Equal, "FI", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "ﬁ", FillAndText, false),
        ],
    );
    assert_valid(
        "Kelvin sign U+212A vs K",
        vec![
            text_cf(&["r1"], &["s"], Equal, "\u{212A}", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "K", FillAndText, false),
        ],
    );
    assert_valid(
        "Kelvin sign U+212A vs k",
        vec![
            text_cf(&["r1"], &["s"], Equal, "\u{212A}", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "k", FillAndText, false),
        ],
    );

    // 3. Existing ASCII and Latin accented parity preserved
    assert_shadowed(
        "Latin accented É before é",
        vec![
            text_cf(&["r1"], &["s"], Equal, "É", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "é", FillAndText, false),
        ],
    );
    assert_shadowed(
        "ASCII PASS before pass",
        vec![
            text_cf(&["r1"], &["s"], Equal, "PASS", FillAndText, false),
            text_cf(&["r1"], &["s"], Equal, "pass", FillAndText, false),
        ],
    );
}
