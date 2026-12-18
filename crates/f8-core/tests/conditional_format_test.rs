use std::io::Read;

use f8_core::compiler::emission::EmissionOptions;
use f8_core::compiler::error::{CompilerError, ErrorDiagnostic};
use f8_core::compiler::eval::EvalError;
use f8_core::compiler::ir::id::CellId;
use f8_core::compiler::{Compiler, col_to_excel_col};
use f8_core::model::conditional_format::{
    CellComparisonOp, ConditionalFormatRule, ConditionalFormatSpec, DiscreteFormatStyle,
    MAX_EXCEL_FORMULA_STRING_UTF16, ScaleAnchor, ScaleAnchorSlot, ScaleDirection, SemanticTone,
    ThresholdValue, ToneStyleMode,
};
use f8_core::model::error::ModelError;
use f8_core::model::format::{FormatPreset, SemanticStyle};
use f8_core::model::id::{ColId, RowId, SheetId, TableId};
use f8_core::model::manifest::{ProjectManifest, SheetLayoutSpec, SheetSpec};
use f8_core::model::table::{CellInput, ColumnSpec, RowSpec, TableSpec};
use f8_core::model::theme::{ConditionalFormatThemeConfig, Theme, ThemeSpec, ToneStyle};
use f8_core::value::ValueType;

fn must<T, E: std::fmt::Debug>(res: Result<T, E>, context: &str) -> T {
    match res {
        Ok(val) => val,
        Err(err) => panic!("{context}: unexpected Err({err:?})"),
    }
}

fn must_err<T: std::fmt::Debug, E>(res: Result<T, E>, context: &str) -> E {
    match res {
        Ok(val) => panic!("{context}: expected Err, got Ok({val:?})"),
        Err(err) => err,
    }
}

fn must_some<T>(opt: Option<T>, context: &str) -> T {
    match opt {
        Some(val) => val,
        None => panic!("{context}: expected Some, got None"),
    }
}

fn read_zip_entry(buffer: &[u8], name: &str) -> String {
    let mut archive = must(
        zip::ZipArchive::new(std::io::Cursor::new(buffer)),
        "open xlsx zip archive",
    );
    let mut file = must(
        archive.by_name(name),
        &format!("missing zip entry '{name}'"),
    );
    let mut content = String::new();
    must(file.read_to_string(&mut content), "read zip entry as UTF-8");
    content
}

fn single_sheet_manifest(
    table_id: &str,
    layout: SheetLayoutSpec,
    theme: ThemeSpec,
) -> ProjectManifest {
    ProjectManifest {
        model_name: "CFTestModel".to_string(),
        theme,
        sheets: vec![SheetSpec {
            name: "Main".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: false,
            layout,
            print: None,
            bands: SheetSpec::stacked_bands([TableId::from(table_id)]),
        }],
    }
}

fn extract_tag_slice<'a>(xml: &'a str, open_tag: &str, close_tag: &str) -> &'a str {
    let start = must_some(
        xml.find(open_tag),
        &format!("expected '{open_tag}' in XML:\n{xml}"),
    );
    let rel_end = must_some(
        xml[start..].find(close_tag),
        &format!("expected '{close_tag}' after '{open_tag}' in XML:\n{xml}"),
    );
    &xml[start..(start + rel_end + close_tag.len())]
}

fn extract_dxf_elements(styles_xml: &str) -> Vec<&str> {
    let dxfs_block = extract_tag_slice(styles_xml, "<dxfs", "</dxfs>");
    let mut out = Vec::new();
    let mut cursor = dxfs_block;
    while let Some(start) = cursor.find("<dxf>") {
        let rest = &cursor[start..];
        let end = must_some(rest.find("</dxf>"), "closing </dxf>") + "</dxf>".len();
        out.push(&rest[..end]);
        cursor = &rest[end..];
    }
    out
}

// ============================================================================
// Scenario 1: Stacked cell_compare rules with priority, stop_if_true, and ToneStyleMode
// ============================================================================

#[test]
fn test_scenario_1_stacked_cell_compare_priority_stop_if_true_and_dxf_modes() {
    let mut table = TableSpec::new("Covenants", "Debt Covenants");
    table
        .columns
        .push(ColumnSpec::descriptor("metric", "Metric"));
    table.columns.push(
        ColumnSpec::new("y1")
            .with_header("2024E")
            .with_format(Some(FormatPreset::Multiple)),
    );
    table.columns.push(
        ColumnSpec::new("y2")
            .with_header("2025E")
            .with_format(Some(FormatPreset::Multiple)),
    );
    table.columns.push(
        ColumnSpec::new("y3")
            .with_header("2026E")
            .with_format(Some(FormatPreset::Multiple)),
    );

    table.rows.push(
        RowSpec::new("dscr")
            .with_style(Some(SemanticStyle::Total))
            .with_cell("metric", "DSCR")
            .with_cell("y1", 1.05)
            .with_cell("y2", 1.22)
            .with_cell("y3", 1.50),
    );
    table.rows.push(
        RowSpec::new("check_neutral")
            .with_cell("metric", "Headroom")
            .with_expr(r#"@table["dscr", @col] - 1.15"#),
    );

    let cols = vec![ColId::from("y1"), ColId::from("y2"), ColId::from("y3")];
    table = table
        .with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("dscr")],
            cols: cols.clone(),
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::LessThan,
                value: ThresholdValue::Number { value: 1.15 },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Negative,
                    mode: ToneStyleMode::FillOnly,
                },
                stop_if_true: true,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("dscr")],
            cols: cols.clone(),
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::LessThan,
                value: ThresholdValue::Number { value: 1.30 },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Warning,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: true,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("dscr")],
            cols: cols.clone(),
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::GreaterThanOrEqual,
                value: ThresholdValue::Number { value: 1.30 },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Positive,
                    mode: ToneStyleMode::TextOnly,
                },
                stop_if_true: false,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("check_neutral")],
            cols,
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::LessThanOrEqual,
                value: ThresholdValue::Number { value: 0.0 },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Neutral,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: false,
            },
        });

    let manifest = single_sheet_manifest("Covenants", SheetLayoutSpec::Auto, ThemeSpec::default());
    let compiled = must(Compiler::compile(&manifest, &[table]), "compile covenants");
    let xlsx = must(
        compiled.emit_workbook(&EmissionOptions::default()),
        "emit covenants xlsx",
    );

    let sheet_xml = read_zip_entry(&xlsx, "xl/worksheets/sheet1.xml");
    let styles_xml = read_zip_entry(&xlsx, "xl/styles.xml");

    let rule1 = r#"<cfRule type="cellIs" dxfId="0" priority="1" stopIfTrue="1" operator="lessThan"><formula>1.15</formula></cfRule>"#;
    let rule2 = r#"<cfRule type="cellIs" dxfId="1" priority="2" stopIfTrue="1" operator="lessThan"><formula>1.3</formula></cfRule>"#;
    let rule3 = r#"<cfRule type="cellIs" dxfId="2" priority="3" operator="greaterThanOrEqual"><formula>1.3</formula></cfRule>"#;
    let rule4 = r#"<cfRule type="cellIs" dxfId="3" priority="4" operator="lessThanOrEqual"><formula>0</formula></cfRule>"#;

    let pos1 = must_some(
        sheet_xml.find(rule1),
        &format!("missing rule1:\n{sheet_xml}"),
    );
    let pos2 = must_some(
        sheet_xml.find(rule2),
        &format!("missing rule2:\n{sheet_xml}"),
    );
    let pos3 = must_some(
        sheet_xml.find(rule3),
        &format!("missing rule3:\n{sheet_xml}"),
    );
    let pos4 = must_some(
        sheet_xml.find(rule4),
        &format!("missing rule4:\n{sheet_xml}"),
    );
    assert!(pos1 < pos2 && pos2 < pos3 && pos3 < pos4);

    let dxfs = extract_dxf_elements(&styles_xml);
    assert_eq!(
        dxfs.len(),
        4,
        "Expected 4 distinct DXF entries: {styles_xml}"
    );

    // DXF 0: FillOnly negative (#FEE2E2)
    assert!(
        dxfs[0].contains(r#"<bgColor rgb="FFFEE2E2"/>"#),
        "dxf0: {}",
        dxfs[0]
    );
    assert!(
        !dxfs[0].contains("<font>"),
        "FillOnly must not emit <font>: {}",
        dxfs[0]
    );

    // DXF 1: FillAndText warning (#FEF3C7 fill, #92400E text)
    assert!(
        dxfs[1].contains(r#"<color rgb="FF92400E"/>"#),
        "dxf1: {}",
        dxfs[1]
    );
    assert!(
        dxfs[1].contains(r#"<bgColor rgb="FFFEF3C7"/>"#),
        "dxf1: {}",
        dxfs[1]
    );

    // DXF 2: TextOnly positive (#166534 text)
    assert!(
        dxfs[2].contains(r#"<color rgb="FF166534"/>"#),
        "dxf2: {}",
        dxfs[2]
    );
    assert!(
        !dxfs[2].contains("<fill>"),
        "TextOnly must not emit <fill>: {}",
        dxfs[2]
    );

    // DXF 3: FillAndText neutral (#F5F5F5 fill, #525252 text)
    assert!(
        dxfs[3].contains(r#"<color rgb="FF525252"/>"#),
        "dxf3: {}",
        dxfs[3]
    );
    assert!(
        dxfs[3].contains(r#"<bgColor rgb="FFF5F5F5"/>"#),
        "dxf3: {}",
        dxfs[3]
    );

    for dxf in &dxfs {
        assert!(!dxf.contains("<b/>"), "DXF must not override bold: {dxf}");
        assert!(!dxf.contains("<i/>"), "DXF must not override italic: {dxf}");
        assert!(
            !dxf.contains("<sz"),
            "DXF must not override font size: {dxf}"
        );
        assert!(
            !dxf.contains("<name"),
            "DXF must not override font name: {dxf}"
        );
        assert!(
            !dxf.contains("<border"),
            "DXF must not override border: {dxf}"
        );
        assert!(
            !dxf.contains("<numFmt"),
            "DXF must not override numFmt: {dxf}"
        );
    }
}

// ============================================================================
// Scenario 2: Exact text status flags with safe OpenXML quoting & NA() tolerance
// ============================================================================

#[test]
fn test_scenario_2_exact_text_quoting_and_na_formula_tolerance() {
    let mut table = TableSpec::new("StatusTable", "Covenant Status");
    table.columns.push(ColumnSpec::descriptor("item", "Check"));
    table
        .columns
        .push(ColumnSpec::new("status").with_header("Status"));
    table
        .columns
        .push(ColumnSpec::new("metric").with_header("Metric"));

    table.rows.push(
        RowSpec::new("r1")
            .with_cell("item", "Check 1")
            .with_cell("status", "OK")
            .with_cell("metric", 1.5),
    );
    table.rows.push(
        RowSpec::new("r2")
            .with_cell("item", "Check 2")
            .with_cell("status", "FAIL")
            .with_cell("metric", CellInput::formula("NA()")),
    );
    table.rows.push(
        RowSpec::new("r3")
            .with_cell("item", "Check 3")
            .with_cell("status", "")
            .with_cell("metric", CellInput::formula("1 / 0")),
    );
    table.rows.push(
        RowSpec::new("r4")
            .with_cell("item", "Check 4")
            .with_cell("status", "\"quoted\"")
            .with_cell("metric", 2.0),
    );
    table.rows.push(
        RowSpec::new("r5")
            .with_cell("item", "Check 5")
            .with_cell("status", "123")
            .with_cell("metric", 3.0),
    );

    let all_rows = vec![
        RowId::from("r1"),
        RowId::from("r2"),
        RowId::from("r3"),
        RowId::from("r4"),
        RowId::from("r5"),
    ];
    let status_col = vec![ColId::from("status")];
    let metric_col = vec![ColId::from("metric")];

    table = table
        .with_conditional_format(ConditionalFormatSpec {
            rows: all_rows.clone(),
            cols: status_col.clone(),
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::Equal,
                value: ThresholdValue::Text {
                    value: "FAIL".to_string(),
                },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Negative,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: true,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: all_rows.clone(),
            cols: status_col.clone(),
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::Equal,
                value: ThresholdValue::Text {
                    value: String::new(),
                },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Neutral,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: false,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: all_rows.clone(),
            cols: status_col.clone(),
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::Equal,
                value: ThresholdValue::Text {
                    value: "\"quoted\"".to_string(),
                },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Warning,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: false,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: all_rows.clone(),
            cols: status_col.clone(),
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::NotEqual,
                value: ThresholdValue::Text {
                    value: "123".to_string(),
                },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Positive,
                    mode: ToneStyleMode::TextOnly,
                },
                stop_if_true: false,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: all_rows.clone(),
            cols: status_col,
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::Equal,
                value: ThresholdValue::Text {
                    value: "XLOOKUP(1,2,3)".to_string(),
                },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Neutral,
                    mode: ToneStyleMode::TextOnly,
                },
                stop_if_true: false,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: all_rows,
            cols: metric_col,
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::GreaterThan,
                value: ThresholdValue::Number { value: 1.75 },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Positive,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: false,
            },
        });

    let manifest =
        single_sheet_manifest("StatusTable", SheetLayoutSpec::Auto, ThemeSpec::default());
    let compiled = must(
        Compiler::compile(&manifest, &[table]),
        "compile status table",
    );
    let xlsx = must(
        compiled.emit_workbook(&EmissionOptions::default()),
        "emit status xlsx",
    );
    let sheet_xml = read_zip_entry(&xlsx, "xl/worksheets/sheet1.xml");

    assert!(
        sheet_xml.contains(r#"operator="equal"><formula>"FAIL"</formula>"#),
        "Expected quoted FAIL formula:\n{sheet_xml}"
    );
    assert!(
        sheet_xml.contains(r#"operator="equal"><formula>""</formula>"#),
        "Expected quoted empty-string formula:\n{sheet_xml}"
    );
    assert!(
        sheet_xml.contains(r#"operator="equal"><formula>"""quoted"""</formula>"#),
        "Expected escaped quoted string formula:\n{sheet_xml}"
    );
    assert!(
        sheet_xml.contains(r#"operator="notEqual"><formula>"123"</formula>"#),
        "Expected quoted numeric-looking string formula:\n{sheet_xml}"
    );
    assert!(
        sheet_xml.contains(r#"operator="equal"><formula>"XLOOKUP(1,2,3)"</formula>"#),
        "Expected future-function-like text string NOT to be _xlfn.-mangled:\n{sheet_xml}"
    );
    assert!(
        sheet_xml.contains(r#"operator="greaterThan"><formula>1.75</formula>"#),
        "Expected numeric rule on NA()-bearing column:\n{sheet_xml}"
    );
}

// ============================================================================
// Scenario 3: TwoColorScale & ThreeColorScale multi-range packing (grid & auto)
// ============================================================================

#[test]
fn test_scenario_3_color_scales_grid_layout_spanned_descriptor_multi_range_and_literals() {
    let mut table = TableSpec::new("Sensitivity", "IRR Sensitivity");
    table
        .columns
        .push(ColumnSpec::descriptor("row_label", "WACC"));
    table
        .columns
        .push(ColumnSpec::new("c1").with_header("8.0x"));
    table
        .columns
        .push(ColumnSpec::new("c2").with_header("9.0x"));
    table.columns.push(ColumnSpec::gutter());
    table
        .columns
        .push(ColumnSpec::descriptor("mid_note", "Notes"));
    table
        .columns
        .push(ColumnSpec::new("c3").with_header("10.0x"));
    table
        .columns
        .push(ColumnSpec::new("c4").with_header("11.0x"));

    let long_mid_note = "Extended commentary forcing multi-column descriptor span";

    table.rows.push(
        RowSpec::new("r1")
            .with_cell("row_label", "7.0%")
            .with_cell("c1", 10.0)
            .with_cell("c2", 12.0)
            .with_cell("mid_note", long_mid_note)
            .with_cell("c3", 14.0)
            .with_cell("c4", 16.0),
    );
    table.rows.push(
        RowSpec::new("r2")
            .with_cell("row_label", "8.0%")
            .with_cell("c1", 8.0)
            .with_cell("c2", 10.0)
            .with_cell("mid_note", "Base")
            .with_cell("c3", 12.0)
            .with_cell("c4", 14.0),
    );
    table.rows.push(RowSpec::section_header("Downside Cases"));
    table.rows.push(
        RowSpec::new("r3")
            .with_cell("row_label", "9.0%")
            .with_cell("c1", 6.0)
            .with_cell("c2", 8.0)
            .with_cell("mid_note", "Low")
            .with_cell("c3", 10.0)
            .with_cell("c4", 12.0),
    );
    table.rows.push(RowSpec::gutter());
    table.rows.push(
        RowSpec::new("r4")
            .with_cell("row_label", "10.0%")
            .with_cell("c1", 4.0)
            .with_cell("c2", 6.0)
            .with_cell("mid_note", "Stress")
            .with_cell("c3", 8.0)
            .with_cell("c4", CellInput::null()),
    );

    let unsorted_rows = vec![
        RowId::from("r4"),
        RowId::from("r1"),
        RowId::from("r3"),
        RowId::from("r2"),
    ];
    let unsorted_cols = vec![
        ColId::from("c4"),
        ColId::from("c1"),
        ColId::from("c3"),
        ColId::from("c2"),
    ];

    table = table
        .with_conditional_format(ConditionalFormatSpec {
            rows: unsorted_rows.clone(),
            cols: unsorted_cols.clone(),
            rule: ConditionalFormatRule::ThreeColorScale {
                direction: ScaleDirection::LowIsGood,
                min: ScaleAnchor::Lowest,
                mid: ScaleAnchor::Number { value: -0.0 },
                max: ScaleAnchor::Highest,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: unsorted_rows,
            cols: unsorted_cols,
            rule: ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Percentile { value: 10.0 },
                max: ScaleAnchor::Percentile { value: 90.0 },
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::GreaterThan,
                value: ThresholdValue::Number { value: 1e-20 },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Positive,
                    mode: ToneStyleMode::FillOnly,
                },
                stop_if_true: false,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c2")],
            rule: ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Number { value: 1e-20 },
                max: ScaleAnchor::Number { value: 1e16 },
            },
        });

    let manifest = single_sheet_manifest(
        "Sensitivity",
        SheetLayoutSpec::grid_with_col_width(12.0),
        ThemeSpec::default(),
    );
    let compiled = must(
        Compiler::compile(&manifest, &[table]),
        "compile grid matrix",
    );

    let placement = must_some(
        compiled.layout_map.get_table(&TableId::from("Sensitivity")),
        "Sensitivity placement",
    );
    let (mid_note_start, mid_note_end) = placement.col_spans[4];
    assert!(
        mid_note_end > mid_note_start,
        "Expected intervening descriptor column to span multiple grid columns, got ({mid_note_start}, {mid_note_end})"
    );

    let coord = |r: &str, c: &str| {
        must_some(
            compiled
                .layout_map
                .get_cell(&CellId::new("Sensitivity", r, c)),
            "cell coord",
        )
    };
    let r1 = coord("r1", "c1").row + 1;
    let r2 = coord("r2", "c1").row + 1;
    let r3 = coord("r3", "c1").row + 1;
    let r4 = coord("r4", "c1").row + 1;
    let c1 = col_to_excel_col(coord("r1", "c1").col);
    let c2 = col_to_excel_col(coord("r1", "c2").col);
    let c3 = col_to_excel_col(coord("r1", "c3").col);
    let c4 = col_to_excel_col(coord("r1", "c4").col);

    assert_eq!(r2, r1 + 1);
    assert_eq!(r3, r2 + 2);
    assert_eq!(r4, r3 + 2);
    assert!(coord("r1", "c3").col > coord("r1", "c2").col + 2);

    let expected_sqref = format!(
        "{c1}{r1}:{c2}{r2} {c3}{r1}:{c4}{r2} {c1}{r3}:{c2}{r3} {c3}{r3}:{c4}{r3} {c1}{r4}:{c2}{r4} {c3}{r4}:{c4}{r4}"
    );

    let xlsx = must(
        compiled.emit_workbook(&EmissionOptions::default()),
        "emit grid xlsx",
    );
    let sheet_xml = read_zip_entry(&xlsx, "xl/worksheets/sheet1.xml");

    assert!(
        sheet_xml.contains(&format!(
            r#"<conditionalFormatting sqref="{expected_sqref}">"#
        )),
        "Expected canonical multi-range sqref '{expected_sqref}' in sheet XML:\n{sheet_xml}"
    );

    let expected_three_scale = concat!(
        r#"<cfRule type="colorScale" priority="1"><colorScale>"#,
        r#"<cfvo type="min" val="0"/>"#,
        r#"<cfvo type="num" val="0"/>"#,
        r#"<cfvo type="max" val="0"/>"#,
        r#"<color rgb="FFBBF7D0"/>"#,
        r#"<color rgb="FFFFFFFF"/>"#,
        r#"<color rgb="FFFECACA"/>"#,
        r#"</colorScale></cfRule>"#
    );
    assert!(
        sheet_xml.contains(expected_three_scale),
        "Expected reversed ThreeColorScale XML:\n{sheet_xml}"
    );

    let expected_two_scale = concat!(
        r#"<cfRule type="colorScale" priority="2"><colorScale>"#,
        r#"<cfvo type="percentile" val="10"/>"#,
        r#"<cfvo type="percentile" val="90"/>"#,
        r#"<color rgb="FFFFFFFF"/>"#,
        r#"<color rgb="FFBFDBFE"/>"#,
        r#"</colorScale></cfRule>"#
    );
    assert!(
        sheet_xml.contains(expected_two_scale),
        "Expected TwoColorScale XML:\n{sheet_xml}"
    );

    assert!(
        sheet_xml.contains(r#"<formula>1E-20</formula>"#),
        "Expected 1E-20 formula in sheet XML:\n{sheet_xml}"
    );
    assert!(
        sheet_xml.contains(r#"<cfvo type="num" val="1E-20"/><cfvo type="num" val="1E16"/>"#),
        "Expected scientific notation cfvo values in sheet XML:\n{sheet_xml}"
    );
}

#[test]
fn test_scenario_3_auto_layout_multi_range_and_two_color_low_is_good() {
    let mut table = TableSpec::new("AutoMatrix", "Auto Matrix");
    table.columns.push(ColumnSpec::descriptor("item", "Item"));
    table.columns.push(ColumnSpec::new("a").with_header("A"));
    table.columns.push(ColumnSpec::gutter());
    table.columns.push(ColumnSpec::new("b").with_header("B"));

    table.rows.push(
        RowSpec::new("r1")
            .with_cell("item", "Row 1")
            .with_cell("a", 1.0)
            .with_cell("b", 2.0),
    );
    table.rows.push(RowSpec::section_header("Break"));
    table.rows.push(
        RowSpec::new("r2")
            .with_cell("item", "Row 2")
            .with_cell("a", 3.0)
            .with_cell("b", 4.0),
    );

    table = table.with_conditional_format(ConditionalFormatSpec {
        rows: vec![RowId::from("r1"), RowId::from("r2")],
        cols: vec![ColId::from("a"), ColId::from("b")],
        rule: ConditionalFormatRule::TwoColorScale {
            direction: ScaleDirection::LowIsGood,
            min: ScaleAnchor::Lowest,
            max: ScaleAnchor::Highest,
        },
    });

    let manifest = single_sheet_manifest("AutoMatrix", SheetLayoutSpec::Auto, ThemeSpec::default());
    let compiled = must(
        Compiler::compile(&manifest, &[table]),
        "compile auto matrix",
    );
    let coord = |r: &str, c: &str| {
        let p = must_some(
            compiled
                .layout_map
                .get_cell(&CellId::new("AutoMatrix", r, c)),
            "cell coord",
        );
        format!("{}{}", col_to_excel_col(p.col), p.row + 1)
    };
    let expected_sqref = format!(
        "{} {} {} {}",
        coord("r1", "a"),
        coord("r1", "b"),
        coord("r2", "a"),
        coord("r2", "b")
    );

    let xlsx = must(
        compiled.emit_workbook(&EmissionOptions::default()),
        "emit auto xlsx",
    );
    let sheet_xml = read_zip_entry(&xlsx, "xl/worksheets/sheet1.xml");
    assert!(
        sheet_xml.contains(&format!(
            r#"<conditionalFormatting sqref="{expected_sqref}">"#
        )),
        "Expected 4 single-cell rects in sqref '{expected_sqref}':\n{sheet_xml}"
    );
    assert!(
        sheet_xml.contains(r#"<color rgb="FFBFDBFE"/><color rgb="FFFFFFFF"/>"#),
        "Expected reversed TwoColorScale LowIsGood colors:\n{sheet_xml}"
    );
}

// ============================================================================
// Scenario 4: Theme customization and legacy backward compatibility
// ============================================================================

#[test]
fn test_scenario_4_theme_legacy_compat_and_customization() {
    let default_json = must(
        serde_json::to_value(Theme::corporate_navy()),
        "serialize default theme",
    );
    let cf_obj = must_some(
        default_json.get("conditional_formats"),
        "conditional_formats in default theme",
    );
    assert_eq!(cf_obj["positive"]["fill"], "#DCFCE7");
    assert_eq!(cf_obj["positive"]["text"], "#166534");
    assert_eq!(cf_obj["negative"]["fill"], "#FEE2E2");
    assert_eq!(cf_obj["negative"]["text"], "#991B1B");
    assert_eq!(cf_obj["warning"]["fill"], "#FEF3C7");
    assert_eq!(cf_obj["warning"]["text"], "#92400E");
    assert_eq!(cf_obj["neutral"]["fill"], "#F5F5F5");
    assert_eq!(cf_obj["neutral"]["text"], "#525252");
    assert_eq!(cf_obj["diverging_low"], "#FECACA");
    assert_eq!(cf_obj["diverging_mid"], "#FFFFFF");
    assert_eq!(cf_obj["diverging_high"], "#BBF7D0");
    assert_eq!(cf_obj["sequential_low"], "#FFFFFF");
    assert_eq!(cf_obj["sequential_high"], "#BFDBFE");

    let mut legacy_json = default_json;
    must_some(legacy_json.as_object_mut(), "theme json object").remove("conditional_formats");
    let legacy_theme: Theme = must(
        serde_json::from_value(legacy_json),
        "deserialize legacy theme",
    );
    assert_eq!(
        legacy_theme.conditional_formats,
        ConditionalFormatThemeConfig::default()
    );

    let make_table = || {
        let mut t = TableSpec::new("T", "Checks");
        t.columns.push(ColumnSpec::new("v").with_header("Val"));
        t.rows.push(RowSpec::new("r1").with_cell("v", 1.0));
        t.rows.push(RowSpec::new("r2").with_cell("v", 5.0));
        t.with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1"), RowId::from("r2")],
            cols: vec![ColId::from("v")],
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::LessThan,
                value: ThresholdValue::Number { value: 2.0 },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Negative,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: false,
            },
        })
        .with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1"), RowId::from("r2")],
            cols: vec![ColId::from("v")],
            rule: ConditionalFormatRule::ThreeColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Lowest,
                mid: ScaleAnchor::Percentile { value: 50.0 },
                max: ScaleAnchor::Highest,
            },
        })
    };

    let legacy_manifest = single_sheet_manifest(
        "T",
        SheetLayoutSpec::Auto,
        ThemeSpec::Custom(Box::new(legacy_theme)),
    );
    let legacy_xlsx = must(
        Compiler::emit_workbook(
            &legacy_manifest,
            &[make_table()],
            &EmissionOptions::default(),
        ),
        "emit legacy theme workbook",
    );
    let legacy_styles = read_zip_entry(&legacy_xlsx, "xl/styles.xml");
    let legacy_sheet = read_zip_entry(&legacy_xlsx, "xl/worksheets/sheet1.xml");
    assert!(legacy_styles.contains(r#"<bgColor rgb="FFFEE2E2"/>"#));
    assert!(legacy_styles.contains(r#"<color rgb="FF991B1B"/>"#));
    assert!(legacy_sheet.contains(r#"<color rgb="FFBBF7D0"/>"#));

    let mut custom_theme = Theme::corporate_navy();
    custom_theme.conditional_formats.negative = ToneStyle {
        fill: "#112233".to_string(),
        text: "#445566".to_string(),
    };
    custom_theme.conditional_formats.diverging_high = "#778899".to_string();

    let custom_manifest = single_sheet_manifest(
        "T",
        SheetLayoutSpec::Auto,
        ThemeSpec::Custom(Box::new(custom_theme)),
    );
    let custom_xlsx = must(
        Compiler::emit_workbook(
            &custom_manifest,
            &[make_table()],
            &EmissionOptions::default(),
        ),
        "emit custom theme workbook",
    );
    let custom_styles = read_zip_entry(&custom_xlsx, "xl/styles.xml");
    let custom_sheet = read_zip_entry(&custom_xlsx, "xl/worksheets/sheet1.xml");
    assert!(custom_styles.contains(r#"<bgColor rgb="FF112233"/>"#));
    assert!(custom_styles.contains(r#"<color rgb="FF445566"/>"#));
    assert!(custom_sheet.contains(r#"<color rgb="FF778899"/>"#));
}

// ============================================================================
// Scenario 5: Pass 1 schema validation, strict serde, and post-Pass-4 static validation
// ============================================================================

fn base_numeric_table() -> TableSpec {
    let mut t = TableSpec::new("Base", "Base");
    t.columns.push(ColumnSpec::descriptor("label", "Label"));
    t.columns.push(ColumnSpec::new("c1").with_header("C1"));
    t.columns.push(ColumnSpec::new("c2").with_header("C2"));
    t.rows.push(
        RowSpec::new("r1")
            .with_cell("label", "One")
            .with_cell("c1", 10.0)
            .with_cell("c2", 20.0),
    );
    t.rows.push(
        RowSpec::new("r2")
            .with_cell("label", "Two")
            .with_cell("c1", 30.0)
            .with_cell("c2", 40.0),
    );
    t
}

#[test]
fn test_scenario_5_pass_1_schema_validation_errors_and_diagnostics() {
    let sample_rule = ConditionalFormatRule::CellCompare {
        op: CellComparisonOp::LessThan,
        value: ThresholdValue::Number { value: 0.0 },
        style: DiscreteFormatStyle {
            tone: SemanticTone::Negative,
            mode: ToneStyleMode::FillAndText,
        },
        stop_if_true: false,
    };

    // Empty rows
    let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
        rows: vec![],
        cols: vec![ColId::from("c1")],
        rule: sample_rule.clone(),
    });
    let err = must_err(t.validate(), "empty rows");
    assert!(matches!(
        err,
        ModelError::EmptyConditionalFormatRows { rule_index: 0, .. }
    ));
    assert!(matches!(
        CompilerError::Model(err).diagnostic(),
        ErrorDiagnostic::SpecificationError { table: Some(ref name), .. } if name == "Base"
    ));

    // Empty cols
    let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
        rows: vec![RowId::from("r1")],
        cols: vec![],
        rule: sample_rule.clone(),
    });
    assert!(matches!(
        must_err(t.validate(), "empty cols"),
        ModelError::EmptyConditionalFormatCols { rule_index: 0, .. }
    ));

    // Duplicate row ID
    let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
        rows: vec![RowId::from("r1"), RowId::from("r1")],
        cols: vec![ColId::from("c1")],
        rule: sample_rule.clone(),
    });
    assert!(matches!(
        must_err(t.validate(), "duplicate row"),
        ModelError::DuplicateConditionalFormatRow { ref row, .. } if row == &RowId::from("r1")
    ));

    // Duplicate col ID
    let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
        rows: vec![RowId::from("r1")],
        cols: vec![ColId::from("c1"), ColId::from("c1")],
        rule: sample_rule.clone(),
    });
    assert!(matches!(
        must_err(t.validate(), "duplicate col"),
        ModelError::DuplicateConditionalFormatCol { ref column, .. } if column == &ColId::from("c1")
    ));

    // Unknown row ID
    let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
        rows: vec![RowId::from("missing_row")],
        cols: vec![ColId::from("c1")],
        rule: sample_rule.clone(),
    });
    assert!(matches!(
        must_err(t.validate(), "unknown row"),
        ModelError::UnknownConditionalFormatRow { ref row, .. } if row == &RowId::from("missing_row")
    ));

    // Unknown col ID
    let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
        rows: vec![RowId::from("r1")],
        cols: vec![ColId::from("missing_col")],
        rule: sample_rule.clone(),
    });
    assert!(matches!(
        must_err(t.validate(), "unknown col"),
        ModelError::UnknownConditionalFormatCol { ref column, .. } if column == &ColId::from("missing_col")
    ));

    // Descriptor column rejected across ALL 3 rule variants
    let descriptor_rules = [
        sample_rule,
        ConditionalFormatRule::TwoColorScale {
            direction: ScaleDirection::HighIsGood,
            min: ScaleAnchor::Lowest,
            max: ScaleAnchor::Highest,
        },
        ConditionalFormatRule::ThreeColorScale {
            direction: ScaleDirection::HighIsGood,
            min: ScaleAnchor::Lowest,
            mid: ScaleAnchor::Percentile { value: 50.0 },
            max: ScaleAnchor::Highest,
        },
    ];
    for rule in descriptor_rules {
        let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("label")],
            rule,
        });
        assert!(matches!(
            must_err(t.validate(), "descriptor col"),
            ModelError::ConditionalFormatDescriptorColumn { ref column, .. } if column == &ColId::from("label")
        ));
    }

    // Ordering ops rejected on ThresholdValue::Text
    for op in [
        CellComparisonOp::GreaterThan,
        CellComparisonOp::GreaterThanOrEqual,
        CellComparisonOp::LessThan,
        CellComparisonOp::LessThanOrEqual,
    ] {
        let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::CellCompare {
                op,
                value: ThresholdValue::Text {
                    value: "OK".to_string(),
                },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Positive,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: false,
            },
        });
        assert!(matches!(
            must_err(t.validate(), "ordering op on text"),
            ModelError::InvalidTextComparisonOp { op: actual_op, .. } if actual_op == op
        ));
    }

    // Text UTF-16 length limit (255 OK, 256 ASCII & 128 surrogate-pair emoji fail)
    let t_ok = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
        rows: vec![RowId::from("r1")],
        cols: vec![ColId::from("c1")],
        rule: ConditionalFormatRule::CellCompare {
            op: CellComparisonOp::Equal,
            value: ThresholdValue::Text {
                value: "a".repeat(MAX_EXCEL_FORMULA_STRING_UTF16),
            },
            style: DiscreteFormatStyle {
                tone: SemanticTone::Positive,
                mode: ToneStyleMode::FillAndText,
            },
            stop_if_true: false,
        },
    });
    assert!(t_ok.validate().is_ok());

    for too_long in ["a".repeat(256), "\u{1F600}".repeat(128)] {
        let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::Equal,
                value: ThresholdValue::Text { value: too_long },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Positive,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: false,
            },
        });
        assert!(matches!(
            must_err(t.validate(), "text too long"),
            ModelError::ConditionalFormatTextTooLong {
                utf16_len: 256,
                max: 255,
                ..
            }
        ));
    }

    // Invalid ScaleAnchor slots
    let bad_slot_rules = [
        (
            ScaleAnchorSlot::Max,
            "lowest",
            ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Lowest,
                max: ScaleAnchor::Lowest,
            },
        ),
        (
            ScaleAnchorSlot::Min,
            "highest",
            ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Highest,
                max: ScaleAnchor::Highest,
            },
        ),
        (
            ScaleAnchorSlot::Mid,
            "lowest",
            ConditionalFormatRule::ThreeColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Lowest,
                mid: ScaleAnchor::Lowest,
                max: ScaleAnchor::Highest,
            },
        ),
        (
            ScaleAnchorSlot::Mid,
            "highest",
            ConditionalFormatRule::ThreeColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Lowest,
                mid: ScaleAnchor::Highest,
                max: ScaleAnchor::Highest,
            },
        ),
    ];
    for (expected_slot, expected_kind, rule) in bad_slot_rules {
        let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule,
        });
        assert!(matches!(
            must_err(t.validate(), "bad anchor slot"),
            ModelError::InvalidScaleAnchorSlot { slot, anchor_kind, .. }
                if slot == expected_slot && anchor_kind == expected_kind
        ));
    }

    // Non-finite numeric literals
    for non_finite in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::Equal,
                value: ThresholdValue::Number { value: non_finite },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Positive,
                    mode: ToneStyleMode::FillAndText,
                },
                stop_if_true: false,
            },
        });
        assert!(matches!(
            must_err(t.validate(), "non-finite threshold"),
            ModelError::NonFiniteConditionalFormatNumber { field: "value", .. }
        ));

        let t_scale = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Number { value: non_finite },
                max: ScaleAnchor::Highest,
            },
        });
        assert!(matches!(
            must_err(t_scale.validate(), "non-finite scale anchor"),
            ModelError::NonFiniteConditionalFormatNumber { field: "min", .. }
        ));
    }

    // Percentile outside 0..=100
    for bad_pct in [-0.001, 100.001, f64::NAN, f64::INFINITY] {
        let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Percentile { value: bad_pct },
                max: ScaleAnchor::Highest,
            },
        });
        assert!(matches!(
            must_err(t.validate(), "bad percentile"),
            ModelError::InvalidScalePercentile {
                slot: ScaleAnchorSlot::Min,
                ..
            }
        ));
    }

    // Inverted bounds including mixed ThreeColorScale (min=Number(10), mid=Percentile(50), max=Number(5))
    let inverted_cases = [
        (
            ScaleAnchorSlot::Min,
            ScaleAnchorSlot::Max,
            ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Number { value: 10.0 },
                max: ScaleAnchor::Number { value: 5.0 },
            },
        ),
        (
            ScaleAnchorSlot::Min,
            ScaleAnchorSlot::Mid,
            ConditionalFormatRule::ThreeColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Percentile { value: 60.0 },
                mid: ScaleAnchor::Percentile { value: 50.0 },
                max: ScaleAnchor::Highest,
            },
        ),
        (
            ScaleAnchorSlot::Mid,
            ScaleAnchorSlot::Max,
            ConditionalFormatRule::ThreeColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Lowest,
                mid: ScaleAnchor::Number { value: 12.0 },
                max: ScaleAnchor::Number { value: 10.0 },
            },
        ),
        (
            ScaleAnchorSlot::Min,
            ScaleAnchorSlot::Max,
            ConditionalFormatRule::ThreeColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Number { value: 10.0 },
                mid: ScaleAnchor::Percentile { value: 50.0 },
                max: ScaleAnchor::Number { value: 5.0 },
            },
        ),
    ];
    for (exp_lo, exp_hi, rule) in inverted_cases {
        let t = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule,
        });
        assert!(matches!(
            must_err(t.validate(), "inverted bounds"),
            ModelError::InvertedScaleBounds {
                lower_slot,
                upper_slot,
                ..
            } if lower_slot == exp_lo && upper_slot == exp_hi
        ));
    }

    // Equal bounds are valid (min == max)
    let t_eq = base_numeric_table().with_conditional_format(ConditionalFormatSpec {
        rows: vec![RowId::from("r1")],
        cols: vec![ColId::from("c1")],
        rule: ConditionalFormatRule::TwoColorScale {
            direction: ScaleDirection::HighIsGood,
            min: ScaleAnchor::Number { value: 5.0 },
            max: ScaleAnchor::Number { value: 5.0 },
        },
    });
    assert!(t_eq.validate().is_ok());

    // Invalid theme CF hex color (including "none" and "transparent")
    for bad_hex in ["none", "transparent", "#GGGGGG", "red", "123456"] {
        let mut theme = Theme::corporate_navy();
        theme.conditional_formats.negative.fill = bad_hex.to_string();
        let err = must_err(theme.validate(), "invalid CF theme hex");
        let msg = err.to_string();
        assert!(
            !msg.contains("palette"),
            "InvalidThemeColor message should not hardcode 'palette': {msg}"
        );
        assert!(matches!(
            err,
            ModelError::InvalidThemeColor { ref field, .. }
                if field == "conditional_formats.negative.fill"
        ));
        assert!(matches!(
            CompilerError::Model(err).diagnostic(),
            ErrorDiagnostic::SpecificationError { table: None, .. }
        ));
    }
}

#[test]
fn test_scenario_5_serde_strict_unknown_fields_and_roundtrip() {
    let specs = vec![
        ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::CellCompare {
                op: CellComparisonOp::Equal,
                value: ThresholdValue::Text {
                    value: "OK".to_string(),
                },
                style: DiscreteFormatStyle {
                    tone: SemanticTone::Positive,
                    mode: ToneStyleMode::TextOnly,
                },
                stop_if_true: true,
            },
        },
        ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::LowIsGood,
                min: ScaleAnchor::Lowest,
                max: ScaleAnchor::Percentile { value: 90.0 },
            },
        },
        ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::ThreeColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Number { value: -10.0 },
                mid: ScaleAnchor::Number { value: 0.0 },
                max: ScaleAnchor::Highest,
            },
        },
    ];
    let json = must(serde_json::to_string(&specs), "serialize CF specs");
    let decoded: Vec<ConditionalFormatSpec> =
        must(serde_json::from_str(&json), "deserialize CF specs");
    assert_eq!(decoded, specs);

    assert!(serde_json::from_str::<ScaleAnchor>(r#"{"kind": "lowest", "value": 5}"#).is_err());
    assert!(serde_json::from_str::<ScaleAnchor>(r#"{"kind": "highest", "extra": true}"#).is_err());
    assert!(serde_json::from_str::<ScaleAnchor>(r#"{"kind": "lowest"}"#).is_ok());
    assert!(serde_json::from_str::<ScaleAnchor>(r#"{"kind": "highest"}"#).is_ok());

    assert!(
        serde_json::from_str::<ThresholdValue>(r#"{"kind": "number", "value": 1, "extra": 2}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<DiscreteFormatStyle>(r#"{"tone": "positive", "bold": true}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<ConditionalFormatRule>(
            r#"{"kind": "two_color_scale", "min": {"kind": "lowest"}, "max": {"kind": "highest"}, "stop_if_true": true}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<ConditionalFormatRule>(
            r#"{"kind": "three_color_scale", "min": {"kind": "lowest"}, "mid": {"kind": "percentile", "value": 50}, "max": {"kind": "highest"}, "stop_if_true": true}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<ConditionalFormatSpec>(
            r#"{"rows": ["r1"], "cols": ["c1"], "rule": {"kind": "two_color_scale", "min": {"kind": "lowest"}, "max": {"kind": "highest"}}, "extra": 1}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<ToneStyle>(
            r##"{"fill": "#FFFFFF", "text": "#000000", "bold": true}"##
        )
        .is_err()
    );
}

#[test]
fn test_scenario_5_post_pass_4_static_validation_errors() {
    let make_typed_table = |rule: ConditionalFormatRule, target_col: &str| {
        let mut t = TableSpec::new("Typed", "Typed");
        t.columns
            .push(ColumnSpec::new("num_col").with_header("Num"));
        t.columns
            .push(ColumnSpec::new("txt_col").with_header("Txt"));
        t.columns
            .push(ColumnSpec::new("bool_col").with_header("Bool"));
        t.columns
            .push(ColumnSpec::new("null_col").with_header("Null"));
        t.rows.push(
            RowSpec::new("r1")
                .with_cell("num_col", 42.0)
                .with_cell("txt_col", "OK")
                .with_cell("bool_col", true)
                .with_cell("null_col", CellInput::null()),
        );
        t.with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from(target_col)],
            rule,
        })
    };

    let manifest = single_sheet_manifest("Typed", SheetLayoutSpec::Auto, ThemeSpec::default());

    let num_compare = ConditionalFormatRule::CellCompare {
        op: CellComparisonOp::GreaterThan,
        value: ThresholdValue::Number { value: 10.0 },
        style: DiscreteFormatStyle {
            tone: SemanticTone::Positive,
            mode: ToneStyleMode::FillAndText,
        },
        stop_if_true: false,
    };
    let txt_compare = ConditionalFormatRule::CellCompare {
        op: CellComparisonOp::Equal,
        value: ThresholdValue::Text {
            value: "OK".to_string(),
        },
        style: DiscreteFormatStyle {
            tone: SemanticTone::Positive,
            mode: ToneStyleMode::FillAndText,
        },
        stop_if_true: false,
    };
    let two_scale = ConditionalFormatRule::TwoColorScale {
        direction: ScaleDirection::HighIsGood,
        min: ScaleAnchor::Lowest,
        max: ScaleAnchor::Highest,
    };
    let three_scale = ConditionalFormatRule::ThreeColorScale {
        direction: ScaleDirection::HighIsGood,
        min: ScaleAnchor::Lowest,
        mid: ScaleAnchor::Percentile { value: 50.0 },
        max: ScaleAnchor::Highest,
    };

    let mismatch_cases = [
        (
            num_compare.clone(),
            "txt_col",
            ValueType::Number,
            ValueType::Text,
        ),
        (
            num_compare.clone(),
            "bool_col",
            ValueType::Number,
            ValueType::Boolean,
        ),
        (
            txt_compare.clone(),
            "num_col",
            ValueType::Text,
            ValueType::Number,
        ),
        (
            txt_compare.clone(),
            "bool_col",
            ValueType::Text,
            ValueType::Boolean,
        ),
        (
            two_scale.clone(),
            "txt_col",
            ValueType::Number,
            ValueType::Text,
        ),
        (
            two_scale.clone(),
            "bool_col",
            ValueType::Number,
            ValueType::Boolean,
        ),
        (
            three_scale.clone(),
            "txt_col",
            ValueType::Number,
            ValueType::Text,
        ),
        (
            three_scale.clone(),
            "bool_col",
            ValueType::Number,
            ValueType::Boolean,
        ),
    ];
    for (rule, col, exp_vt, act_vt) in mismatch_cases {
        let tbl = make_typed_table(rule, col);
        let eval_err = must_err(
            Compiler::evaluate(&manifest, std::slice::from_ref(&tbl)),
            "evaluate type mismatch",
        );
        assert!(matches!(
            eval_err,
            CompilerError::Eval(EvalError::ConditionalFormatTypeMismatch {
                expected,
                actual,
                rule_index: 0,
                ..
            }) if expected == exp_vt && actual == act_vt
        ));
        assert!(matches!(
            eval_err.diagnostic(),
            ErrorDiagnostic::F8Error { .. }
        ));

        let compile_err = must_err(
            Compiler::compile(&manifest, &[tbl]),
            "compile type mismatch",
        );
        assert!(matches!(
            compile_err,
            CompilerError::Eval(EvalError::ConditionalFormatTypeMismatch {
                expected,
                actual,
                ..
            }) if expected == exp_vt && actual == act_vt
        ));
    }

    for rule in [num_compare, txt_compare] {
        let tbl = make_typed_table(rule, "null_col");
        let eval_err = must_err(
            Compiler::evaluate(&manifest, std::slice::from_ref(&tbl)),
            "evaluate null target",
        );
        assert!(matches!(
            eval_err,
            CompilerError::Eval(EvalError::ConditionalFormatNullTarget { rule_index: 0, .. })
        ));
        assert!(matches!(
            eval_err.diagnostic(),
            ErrorDiagnostic::F8Error { .. }
        ));

        let compile_err = must_err(Compiler::compile(&manifest, &[tbl]), "compile null target");
        assert!(matches!(
            compile_err,
            CompilerError::Eval(EvalError::ConditionalFormatNullTarget { rule_index: 0, .. })
        ));
    }

    for rule in [two_scale, three_scale] {
        let tbl = make_typed_table(rule, "null_col");
        assert!(Compiler::evaluate(&manifest, std::slice::from_ref(&tbl)).is_ok());
        assert!(Compiler::compile(&manifest, &[tbl]).is_ok());
    }
}

#[test]
fn test_scenario_5_post_pass_4_canonical_manifest_table_ordering() {
    let make_bad_table = |id: &str| {
        let mut t = TableSpec::new(id, id);
        t.columns.push(ColumnSpec::new("c1").with_header("C1"));
        t.rows.push(RowSpec::new("r1").with_cell("c1", "text"));
        t.with_conditional_format(ConditionalFormatSpec {
            rows: vec![RowId::from("r1")],
            cols: vec![ColId::from("c1")],
            rule: ConditionalFormatRule::TwoColorScale {
                direction: ScaleDirection::HighIsGood,
                min: ScaleAnchor::Lowest,
                max: ScaleAnchor::Highest,
            },
        })
    };

    let manifest = ProjectManifest {
        model_name: "OrderTest".to_string(),
        theme: ThemeSpec::default(),
        sheets: vec![SheetSpec {
            name: "Main".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: false,
            layout: SheetLayoutSpec::Auto,
            print: None,
            bands: SheetSpec::stacked_bands([TableId::from("First"), TableId::from("Second")]),
        }],
    };

    let err = must_err(
        Compiler::compile(
            &manifest,
            &[make_bad_table("Second"), make_bad_table("First")],
        ),
        "canonical ordering error",
    );
    assert!(matches!(
        err,
        CompilerError::Eval(EvalError::ConditionalFormatTypeMismatch { ref table, .. })
            if table == &TableId::from("First")
    ));
}

// ============================================================================
// Scenario 6: Byte-for-bit determinism, inspection invariance, and values_only
// ============================================================================

#[test]
fn test_scenario_6_determinism_inspection_invariance_and_values_only() {
    let build_base_table = || {
        let mut t = TableSpec::new("Perf", "Performance");
        t.columns.push(ColumnSpec::descriptor("metric", "Metric"));
        t.columns.push(ColumnSpec::new("y1").with_header("2024E"));
        t.columns.push(ColumnSpec::new("y2").with_header("2025E"));
        t.rows.push(
            RowSpec::new("rev")
                .with_cell("metric", "Revenue")
                .with_cell("y1", 100.0)
                .with_cell("y2", CellInput::formula(r#"@table["rev", "y1"] * 1.15"#)),
        );
        t.rows.push(
            RowSpec::new("margin")
                .with_cell("metric", "Margin")
                .with_cell("y1", 0.20)
                .with_cell("y2", 0.25),
        );
        t
    };

    let build_cf_table = || {
        build_base_table()
            .with_conditional_format(ConditionalFormatSpec {
                rows: vec![RowId::from("margin")],
                cols: vec![ColId::from("y1"), ColId::from("y2")],
                rule: ConditionalFormatRule::CellCompare {
                    op: CellComparisonOp::GreaterThanOrEqual,
                    value: ThresholdValue::Number { value: 0.22 },
                    style: DiscreteFormatStyle {
                        tone: SemanticTone::Positive,
                        mode: ToneStyleMode::FillAndText,
                    },
                    stop_if_true: true,
                },
            })
            .with_conditional_format(ConditionalFormatSpec {
                rows: vec![RowId::from("rev")],
                cols: vec![ColId::from("y1"), ColId::from("y2")],
                rule: ConditionalFormatRule::TwoColorScale {
                    direction: ScaleDirection::HighIsGood,
                    min: ScaleAnchor::Lowest,
                    max: ScaleAnchor::Highest,
                },
            })
    };

    let manifest = single_sheet_manifest("Perf", SheetLayoutSpec::Auto, ThemeSpec::default());

    let compiled_plain = must(Compiler::compile(&manifest, &[build_base_table()]), "plain");
    let compiled_cf_1 = must(Compiler::compile(&manifest, &[build_cf_table()]), "cf1");
    let compiled_cf_2 = must(Compiler::compile(&manifest, &[build_cf_table()]), "cf2");

    assert_eq!(compiled_cf_1.summary(), compiled_plain.summary());
    assert_eq!(compiled_cf_1.errors(), compiled_plain.errors());
    assert_eq!(
        must(
            compiled_cf_1.inspect_table(&TableId::from("Perf")),
            "inspect cf table"
        ),
        must(
            compiled_plain.inspect_table(&TableId::from("Perf")),
            "inspect plain table"
        )
    );
    assert_eq!(
        must(
            compiled_cf_1.inspect_sheet(&SheetId::from("Main")),
            "inspect cf sheet"
        ),
        must(
            compiled_plain.inspect_sheet(&SheetId::from("Main")),
            "inspect plain sheet"
        )
    );
    let target_cell = CellId::new("Perf", "rev", "y2");
    assert_eq!(
        must(
            compiled_cf_1.inspect_cell(&target_cell.table, &target_cell.row, &target_cell.col),
            "inspect cf cell"
        ),
        must(
            compiled_plain.inspect_cell(&target_cell.table, &target_cell.row, &target_cell.col),
            "inspect plain cell"
        )
    );
    let recursive_opts = f8_core::compiler::DependencyTraceOptions {
        recursive: Some(true),
        ..Default::default()
    };
    assert_eq!(
        must(
            compiled_cf_1.precedents_of(&target_cell, &recursive_opts),
            "cf precedents"
        ),
        must(
            compiled_plain.precedents_of(&target_cell, &recursive_opts),
            "plain precedents"
        )
    );
    let seed_cell = CellId::new("Perf", "rev", "y1");
    assert_eq!(
        must(
            compiled_cf_1.dependents_of(&seed_cell, &recursive_opts),
            "cf dependents"
        ),
        must(
            compiled_plain.dependents_of(&seed_cell, &recursive_opts),
            "plain dependents"
        )
    );

    let buf1 = must(
        compiled_cf_1.emit_workbook(&EmissionOptions::default()),
        "emit live 1",
    );
    let buf2 = must(
        compiled_cf_2.emit_workbook(&EmissionOptions::default()),
        "emit live 2",
    );
    assert_eq!(
        buf1, buf2,
        "Default workbook emission must be byte-for-bit deterministic"
    );

    let val_opts = EmissionOptions::new().with_values_only(true);
    let val_buf1 = must(compiled_cf_1.emit_workbook(&val_opts), "emit values_only 1");
    let val_buf2 = must(compiled_cf_2.emit_workbook(&val_opts), "emit values_only 2");
    assert_eq!(
        val_buf1, val_buf2,
        "values_only workbook emission must be byte-for-bit deterministic"
    );

    let live_sheet = read_zip_entry(&buf1, "xl/worksheets/sheet1.xml");
    let val_sheet = read_zip_entry(&val_buf1, "xl/worksheets/sheet1.xml");
    let live_styles = read_zip_entry(&buf1, "xl/styles.xml");
    let val_styles = read_zip_entry(&val_buf1, "xl/styles.xml");

    assert!(live_sheet.contains("<f>"));
    assert!(!val_sheet.contains("<f>"));

    let live_cf_start = must_some(live_sheet.find("<conditionalFormatting"), "live CF start");
    let live_cf_end = must_some(live_sheet.rfind("</conditionalFormatting>"), "live CF end")
        + "</conditionalFormatting>".len();
    let val_cf_start = must_some(val_sheet.find("<conditionalFormatting"), "val CF start");
    let val_cf_end = must_some(val_sheet.rfind("</conditionalFormatting>"), "val CF end")
        + "</conditionalFormatting>".len();
    assert_eq!(
        &live_sheet[live_cf_start..live_cf_end],
        &val_sheet[val_cf_start..val_cf_end],
        "values_only emission must preserve all conditionalFormatting XML blocks verbatim"
    );
    assert_eq!(
        extract_dxf_elements(&live_styles),
        extract_dxf_elements(&val_styles),
        "values_only emission must preserve all <dxf> entries verbatim"
    );
}
