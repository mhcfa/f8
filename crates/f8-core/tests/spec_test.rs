#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use f8_core::model::{
    AxisRole, BandSpec, CellInput, ColId, ColumnSpec, CurrencyCode, DetailedCellInput,
    FormatPreset, FreezePanes, LaneSpec, ModelError, ProjectManifest, RowSpec,
    SectionHeaderRowSpec, SemanticStyle, SheetSpec, TableId, TableSpec, ThemeSpec, ValueLiteral,
};

#[test]
fn test_scenario_1_deserialize_valid_manifest() {
    let json_data = r##"{
        "model_name": "LBO_Simple",
        "theme": "corporate_navy",
        "sheets": [
            {
                "name": "Summary",
                "tab_color": "#00356B",
                "bands": [{ "lanes": [{ "tables": ["Assumptions"] }] }]
            },
            {
                "name": "Model",
                "tab_color": "#228B22",
                "freeze_panes": { "row": 2, "col": 1 },
                "show_gridlines": true,
                "bands": [{ "lanes": [{ "tables": ["IncomeStatement"] }] }]
            }
        ]
    }"##;

    let manifest: ProjectManifest = serde_json::from_str(json_data).unwrap();
    assert_eq!(manifest.model_name, "LBO_Simple");
    assert_eq!(
        manifest.theme,
        ThemeSpec::Name("corporate_navy".to_string())
    );
    assert_eq!(manifest.sheets.len(), 2);
    assert_eq!(manifest.sheets[0].name, "Summary");
    assert_eq!(
        manifest.sheets[0].bands,
        SheetSpec::stacked_bands([TableId::from("Assumptions")])
    );
    assert_eq!(
        manifest.sheets[0].table_ids().collect::<Vec<_>>(),
        vec![&TableId::from("Assumptions")]
    );
    assert!(!manifest.sheets[0].show_gridlines);
    assert!(manifest.sheets[1].show_gridlines);
    assert_eq!(
        manifest.sheets[1].freeze_panes,
        Some(FreezePanes { row: 2, col: 1 })
    );
    assert_eq!(
        manifest.sheets[1].bands,
        SheetSpec::stacked_bands([TableId::from("IncomeStatement")])
    );
    assert!(manifest.validate().is_ok());
}

#[test]
fn test_manifest_duplicate_sheet_name_rejected() {
    let manifest = ProjectManifest {
        model_name: "Test".to_string(),
        theme: Default::default(),
        sheets: vec![
            SheetSpec {
                name: "Model".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("a")]),
            },
            SheetSpec {
                name: "Model".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("b")]),
            },
        ],
    };

    let err = manifest.validate().unwrap_err();
    assert!(matches!(err, ModelError::DuplicateSheetName { sheet } if sheet == "Model"));
}

#[test]
fn test_scenario_2_deserialize_and_validate_assumptions_table() {
    let json_data = r#"{
        "id": "Assumptions",
        "title": "Model Assumptions",
        "columns": [
            { "kind": "data", "id": "parameter", "role": "descriptor", "headers": ["Parameter"] },
            { "kind": "data", "id": "value", "role": "measure", "headers": ["Value"] }
        ],
        "rows": [
            {
                "kind": "data",
                "id": "tax_rate",
                "format": "percentage",
                "cells": {
                    "parameter": { "value": "Corporate Tax Rate", "note": "Federal + blended state rate" },
                    "value": 0.25
                }
            },
            {
                "kind": "data",
                "id": "exit_multiple",
                "format": "multiple",
                "cells": {
                    "parameter": "Exit EV / EBITDA Multiple",
                    "value": 10.0
                }
            }
        ]
    }"#;

    let table: TableSpec = serde_json::from_str(json_data).unwrap();
    assert_eq!(table.id.as_str(), "Assumptions");
    assert_eq!(table.columns.len(), 2);
    assert_eq!(table.columns[0].id().map(|i| i.as_str()), Some("parameter"));
    assert_eq!(table.columns[0].role(), Some(AxisRole::Descriptor));
    assert_eq!(table.columns[1].id().map(|i| i.as_str()), Some("value"));
    assert_eq!(table.columns[1].role(), Some(AxisRole::Measure));
    assert_eq!(table.rows.len(), 2);
    if let RowSpec::Data(d) = &table.rows[0] {
        assert_eq!(d.format, Some(FormatPreset::Percentage));
        assert_eq!(
            d.cells.get(&ColId::from("parameter")),
            Some(&CellInput::Detailed(DetailedCellInput {
                value: Some(ValueLiteral::String("Corporate Tax Rate".to_string())),
                note: Some("Federal + blended state rate".to_string()),
                ..Default::default()
            }))
        );
        assert_eq!(
            d.cells.get(&ColId::from("value")),
            Some(&CellInput::number(0.25))
        );
    } else {
        panic!("expected Data row");
    }
    assert!(table.validate().is_ok());
}

#[test]
fn test_scenario_2_deserialize_and_validate_income_statement_example() {
    let json_data = r#"{
        "id": "IncomeStatement",
        "title": "Income Statement",
        "columns": [
            { "kind": "data", "id": "line_item", "role": "descriptor", "headers": ["Line Item"] },
            { "kind": "data", "id": "2023A", "headers": ["Historical Actuals", "2023A"] },
            { "kind": "data", "id": "2024E", "headers": ["Forecast Projections", "2024E"] },
            { "kind": "data", "id": "2025E", "headers": ["Forecast Projections", "2025E"] },
            { "kind": "data", "id": "2026E", "headers": ["Forecast Projections", "2026E"] },
            { "kind": "data", "id": "2027E", "headers": ["Forecast Projections", "2027E"] }
        ],
        "rows": [
            {
                "kind": "data",
                "id": "revenue",
                "format": "currency",
                "expr": "IncomeStatement[\"revenue\", col.prev] * 1.08",
                "cells": {
                    "line_item": { "value": "Total Revenue", "note": "Actuals from SEC 10-K; forecast assumes 8% constant growth" },
                    "2023A": 100000.0
                }
            },
            {
                "kind": "data",
                "id": "cogs",
                "format": "currency",
                "expr": "IncomeStatement[\"revenue\", @col] * 0.45",
                "cells": {
                    "line_item": "Cost of Goods Sold"
                }
            },
            {
                "kind": "data",
                "id": "gross_profit",
                "format": "currency",
                "expr": "IncomeStatement[\"revenue\", @col] - IncomeStatement[\"cogs\", @col]",
                "cells": {
                    "line_item": "Gross Profit"
                }
            },
            {
                "kind": "data",
                "id": "tax_expense",
                "format": "currency",
                "expr": "IncomeStatement[\"gross_profit\", @col] * Assumptions[\"tax_rate\", \"value\"]",
                "cells": {
                    "line_item": "Income Tax Provision"
                }
            }
        ]
    }"#;

    let table: TableSpec = serde_json::from_str(json_data).unwrap();
    assert_eq!(table.columns.len(), 6);
    assert_eq!(table.columns[0].role(), Some(AxisRole::Descriptor));
    assert_eq!(table.columns[1].role(), Some(AxisRole::Measure));
    assert_eq!(table.rows.len(), 4);
    assert!(table.validate().is_ok());
}

#[test]
fn test_reject_row_specifying_unknown_cell_column() {
    let mut table = sample_table();
    table.rows[0] = table.rows[0]
        .clone()
        .with_cell("nonexistent_col", CellInput::number(1.0));

    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::UnknownCellColumn { table: t, row: r, column: c }
        if t.as_str() == "TestTable" && r.as_str() == "row_1" && c.as_str() == "nonexistent_col"
    ));
}

#[test]
fn test_reject_detailed_cell_with_mutually_exclusive_payload() {
    let mut table = sample_table();
    table.rows[0] = table.rows[0].clone().with_cell(
        "col_1",
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(100.0)),
            expr: Some("1 + 1".to_string()),
            ..Default::default()
        }),
    );

    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::MutuallyExclusiveCellPayload { table: t, row: r, column: c }
        if t.as_str() == "TestTable" && r.as_str() == "row_1" && c.as_str() == "col_1"
    ));
}

#[test]
fn test_reject_detailed_cell_with_empty_payload() {
    let mut table = sample_table();
    table.rows[0] = table.rows[0].clone().with_cell(
        "col_1",
        CellInput::Detailed(DetailedCellInput {
            value: None,
            expr: None,
            format: Some(FormatPreset::Currency),
            ..Default::default()
        }),
    );

    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::EmptyCellPayload { table: t, row: r, column: c }
        if t.as_str() == "TestTable" && r.as_str() == "row_1" && c.as_str() == "col_1"
    ));
}

#[test]
fn test_reject_indent_on_measure_cell() {
    let mut table = sample_table();
    table.columns = vec![
        ColumnSpec::descriptor("desc", "Description"),
        ColumnSpec::new("c1"),
    ];
    table.rows = vec![RowSpec::new("r1").with_cell(
        "c1",
        DetailedCellInput {
            value: Some(ValueLiteral::Number(100.0)),
            indent: Some(1),
            ..Default::default()
        },
    )];
    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::InvalidIndentOnMeasureCell {
            table: t,
            row: r,
            column: c,
            indent: 1,
        }
        if t.as_str() == "TestTable" && r.as_str() == "r1" && c.as_str() == "c1"
    ));
}

#[test]
fn test_reject_primary_descriptor_deserialization() {
    let json = r#""primary_descriptor""#;
    assert!(serde_json::from_str::<AxisRole>(json).is_err());
}

#[test]
fn test_multi_tier_column_headers_serde() {
    let col = ColumnSpec::new("2024E")
        .with_group("Forecast")
        .with_headers(["Year 1", "2024E"]);
    let json = serde_json::to_string(&col).unwrap();
    let deserialized: ColumnSpec = serde_json::from_str(&json).unwrap();
    assert_eq!(col, deserialized);
    assert_eq!(deserialized.group(), Some("Forecast"));
    assert_eq!(
        deserialized.headers(),
        Some(&["Year 1".to_string(), "2024E".to_string()][..])
    );
    assert_eq!(deserialized.header_depth(), 3);
    assert_eq!(deserialized.max_header_chars(), 6);
    assert_eq!(
        ColumnSpec::new("c_group_only")
            .with_group("Summary")
            .header_depth(),
        2
    );
    assert_eq!(ColumnSpec::gutter().header_depth(), 0);
    assert_eq!(ColumnSpec::gutter().max_header_chars(), 0);

    // East Asian wide/fullwidth header characters count as display width 2
    let cjk_col = ColumnSpec::new("c_cjk").with_headers(["2024E", "归母净利润"]);
    assert_eq!(cjk_col.max_header_chars(), 10);
}

#[test]
fn test_reject_empty_or_whitespace_column_group() {
    for invalid_group in ["", "   "] {
        let mut table = TableSpec::new("TestTable", "Title");
        table.columns = vec![ColumnSpec::new("c1").with_group(invalid_group)];
        table.rows = vec![RowSpec::new("r1")];
        let err = table.validate().unwrap_err();
        assert!(matches!(
            err,
            ModelError::EmptyColumnGroup { table: t, column: c }
            if t.as_str() == "TestTable" && c.as_str() == "c1"
        ));
    }
}

#[test]
fn test_tagged_spec_enums_serde() {
    let gutter_col = ColumnSpec::gutter();
    let json_gutter_col = serde_json::to_string(&gutter_col).unwrap();
    assert_eq!(json_gutter_col, r#"{"kind":"gutter"}"#);
    let deser_col: ColumnSpec = serde_json::from_str(&json_gutter_col).unwrap();
    assert_eq!(gutter_col, deser_col);

    let sec_header: RowSpec = SectionHeaderRowSpec::new("Operating Expenses")
        .with_indent(Some(1))
        .into();
    let json_sec = serde_json::to_string(&sec_header).unwrap();
    assert!(json_sec.contains(r#""kind":"section_header""#));
    let deser_row: RowSpec = serde_json::from_str(&json_sec).unwrap();
    assert_eq!(sec_header, deser_row);

    let gutter_row = RowSpec::gutter();
    let json_gutter_row = serde_json::to_string(&gutter_row).unwrap();
    assert_eq!(json_gutter_row, r#"{"kind":"gutter"}"#);
    let deser_grow: RowSpec = serde_json::from_str(&json_gutter_row).unwrap();
    assert_eq!(gutter_row, deser_grow);
}

#[test]
fn test_format_presets() {
    let presets = [
        FormatPreset::Currency,
        FormatPreset::Number,
        FormatPreset::Percentage,
        FormatPreset::Multiple,
        FormatPreset::BasisPoints,
        FormatPreset::Date,
        FormatPreset::Text,
    ];

    for preset in presets {
        let serialized = serde_json::to_string(&preset).unwrap();
        let deserialized: FormatPreset = serde_json::from_str(&serialized).unwrap();
        assert_eq!(preset, deserialized);
    }
}

#[test]
fn test_value_literal_null_and_mixed() {
    let json_data = r#"[123.0, 45.67, "sample", true, null]"#;
    let values: Vec<ValueLiteral> = serde_json::from_str(json_data).unwrap();
    assert_eq!(values.len(), 5);
    assert_eq!(values[0], ValueLiteral::Number(123.0));
    assert_eq!(values[1], ValueLiteral::Number(45.67));
    assert_eq!(values[2], ValueLiteral::String("sample".to_string()));
    assert_eq!(values[3], ValueLiteral::Boolean(true));
    assert_eq!(values[4], ValueLiteral::Null);

    let reserialized = serde_json::to_string(&values).unwrap();
    assert_eq!(reserialized, r#"[123.0,45.67,"sample",true,null]"#);
}

fn sample_table() -> TableSpec {
    TableSpec {
        id: TableId::from("TestTable"),
        title: "Test Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![ColumnSpec::new("col_1"), ColumnSpec::new("col_2")],
        rows: vec![
            RowSpec::new("row_1")
                .with_format(Some(FormatPreset::Number))
                .with_expr("1.0"),
        ],
        conditional_formats: Vec::new(),
    }
}

#[test]
fn test_reject_empty_columns() {
    let mut table = sample_table();
    table.columns.clear();
    let err = table.validate().unwrap_err();
    assert!(matches!(err, ModelError::EmptyColumns { table } if table.as_str() == "TestTable"));
}

#[test]
fn test_reject_empty_rows() {
    let mut table = sample_table();
    table.rows.clear();
    let err = table.validate().unwrap_err();
    assert!(matches!(err, ModelError::EmptyRows { table } if table.as_str() == "TestTable"));
}

#[test]
fn test_reject_duplicate_column_id() {
    let mut table = sample_table();
    table.columns = vec![ColumnSpec::new("col_1"), ColumnSpec::new("col_1")];
    let err = table.validate().unwrap_err();
    assert!(
        matches!(err, ModelError::DuplicateColumnId { column, .. } if column.as_str() == "col_1")
    );
}

#[test]
fn test_reject_duplicate_row_id() {
    let mut table = sample_table();
    table.rows.push(RowSpec::new("row_1").with_expr("2.0"));
    let err = table.validate().unwrap_err();
    assert!(matches!(err, ModelError::DuplicateRowId { row, .. } if row.as_str() == "row_1"));
}

#[test]
fn test_semantic_style_serde() {
    let data: SemanticStyle = serde_json::from_str(r#""data""#).unwrap();
    assert_eq!(data, SemanticStyle::Data);
    assert!(data.is_data());
    assert!(!data.uses_bold_font());

    let bold: SemanticStyle = serde_json::from_str(r#""bold""#).unwrap();
    assert_eq!(bold, SemanticStyle::Bold);
    assert!(bold.is_bold());
    assert!(bold.uses_bold_font());

    let subtotal: SemanticStyle = serde_json::from_str(r#""subtotal""#).unwrap();
    assert_eq!(subtotal, SemanticStyle::Subtotal);
    assert!(subtotal.is_subtotal());
    assert!(subtotal.uses_bold_font());

    let total: SemanticStyle = serde_json::from_str(r#""total""#).unwrap();
    assert_eq!(total, SemanticStyle::Total);
    assert!(total.is_total());
    assert!(total.uses_bold_font());

    assert_eq!(
        serde_json::to_string(&SemanticStyle::Data).unwrap(),
        r#""data""#
    );
    assert_eq!(
        serde_json::to_string(&SemanticStyle::Bold).unwrap(),
        r#""bold""#
    );
    assert_eq!(
        serde_json::to_string(&SemanticStyle::Subtotal).unwrap(),
        r#""subtotal""#
    );
    assert_eq!(
        serde_json::to_string(&SemanticStyle::Total).unwrap(),
        r#""total""#
    );
}

#[test]
fn test_scenario_5_reject_non_numeric_preset_with_decimals_column() {
    let mut table = sample_table();
    table.columns[0] = table.columns[0]
        .clone()
        .with_format(Some(FormatPreset::Date))
        .with_decimals(Some(2));

    let err = table.validate().unwrap_err();
    let ModelError::InvalidPrecisionForPreset {
        context,
        preset,
        decimals,
        ..
    } = err
    else {
        panic!("expected InvalidPrecisionForPreset, got {err:?}");
    };
    assert!(context.contains("column 'col_1'"));
    assert_eq!(preset, FormatPreset::Date);
    assert_eq!(decimals, 2);
}

#[test]
fn test_scenario_5_reject_non_numeric_preset_with_decimals_row() {
    let mut table = sample_table();
    table.rows[0] = table.rows[0]
        .clone()
        .with_format(Some(FormatPreset::Text))
        .with_decimals(Some(0));

    let err = table.validate().unwrap_err();
    let ModelError::InvalidPrecisionForPreset {
        context,
        preset,
        decimals,
        ..
    } = err
    else {
        panic!("expected InvalidPrecisionForPreset, got {err:?}");
    };
    assert!(context.contains("row 'row_1'"));
    assert_eq!(preset, FormatPreset::Text);
    assert_eq!(decimals, 0);

    table.rows[0] = table.rows[0]
        .clone()
        .with_format(Some(FormatPreset::Integer))
        .with_decimals(Some(0));
    let err = table.validate().unwrap_err();
    let ModelError::InvalidPrecisionForPreset {
        context,
        preset,
        decimals,
        ..
    } = err
    else {
        panic!("expected InvalidPrecisionForPreset, got {err:?}");
    };
    assert!(context.contains("row 'row_1'"));
    assert_eq!(preset, FormatPreset::Integer);
    assert_eq!(decimals, 0);
}

#[test]
fn test_scenario_5_reject_non_numeric_preset_with_decimals_cell() {
    let mut table = sample_table();
    table.rows[0] = table.rows[0].clone().with_cell(
        "col_1",
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::String("abc".to_string())),
            expr: None,
            format: Some(FormatPreset::Text),
            decimals: Some(2),
            style: None,
            highlight: None,
            shade: None,
            note: None,
            currency: None,
            indent: None,
        }),
    );

    let err = table.validate().unwrap_err();
    let ModelError::InvalidPrecisionForPreset {
        context,
        preset,
        decimals,
        ..
    } = err
    else {
        panic!("expected InvalidPrecisionForPreset, got {err:?}");
    };
    assert!(context.contains("row 'row_1', column 'col_1'"));
    assert_eq!(preset, FormatPreset::Text);
    assert_eq!(decimals, 2);
}

#[test]
fn test_table_with_semantic_formatting_json_deserialization() {
    let json_data = r#"{
        "id": "FormattingTest",
        "title": "Formatting Test Table",
        "columns": [
            { "kind": "data", "id": "q1", "role": "measure", "style": "subtotal", "highlight": true, "decimals": 1 }
        ],
        "rows": [
            {
                "kind": "data",
                "id": "net_income",
                "style": "total",
                "highlight": true,
                "decimals": 2,
                "cells": {
                    "q1": {
                        "value": 123.45,
                        "style": "data",
                        "highlight": false,
                        "decimals": 4
                    }
                }
            }
        ]
    }"#;

    let table: TableSpec = serde_json::from_str(json_data).unwrap();
    if let ColumnSpec::Data(c) = &table.columns[0] {
        assert_eq!(c.style, Some(SemanticStyle::Subtotal));
        assert_eq!(c.highlight, Some(true));
        assert_eq!(c.decimals, Some(1));
    } else {
        panic!("expected Data column");
    }

    if let RowSpec::Data(r) = &table.rows[0] {
        assert_eq!(r.style, Some(SemanticStyle::Total));
        assert_eq!(r.highlight, Some(true));
        assert_eq!(r.decimals, Some(2));

        let cell = r.cells.get(&ColId::from("q1")).unwrap();
        assert_eq!(cell.style(), Some(SemanticStyle::Data));
        assert_eq!(cell.highlight(), Some(false));
        assert_eq!(cell.decimals(), Some(4));
    } else {
        panic!("expected Data row");
    }
    assert!(table.validate().is_ok());
}

#[test]
fn test_currency_code_metadata_and_excel_escaping() {
    assert_eq!(CurrencyCode::Usd.symbol(), "$");
    assert_eq!(CurrencyCode::Usd.excel_symbol(), "$");
    assert_eq!(CurrencyCode::Eur.symbol(), "€");
    assert_eq!(CurrencyCode::Eur.excel_symbol(), "€");
    assert_eq!(CurrencyCode::Gbp.symbol(), "£");
    assert_eq!(CurrencyCode::Gbp.excel_symbol(), "£");
    assert_eq!(CurrencyCode::Jpy.symbol(), "¥");
    assert_eq!(CurrencyCode::Jpy.excel_symbol(), "¥");
    assert_eq!(CurrencyCode::Cny.symbol(), "¥");
    assert_eq!(CurrencyCode::Cny.excel_symbol(), "¥");
    assert_eq!(CurrencyCode::Chf.symbol(), "CHF");
    assert_eq!(CurrencyCode::Chf.excel_symbol(), "\"CHF\"");
    assert_eq!(CurrencyCode::Cad.symbol(), "C$");
    assert_eq!(CurrencyCode::Cad.excel_symbol(), "\"C$\"");
    assert_eq!(CurrencyCode::Aud.symbol(), "A$");
    assert_eq!(CurrencyCode::Aud.excel_symbol(), "\"A$\"");
    assert_eq!(CurrencyCode::Hkd.symbol(), "HK$");
    assert_eq!(CurrencyCode::Hkd.excel_symbol(), "\"HK$\"");
    assert_eq!(CurrencyCode::Sgd.symbol(), "S$");
    assert_eq!(CurrencyCode::Sgd.excel_symbol(), "\"S$\"");
    assert_eq!(CurrencyCode::Sek.symbol(), "kr");
    assert_eq!(CurrencyCode::Sek.excel_symbol(), "\"kr\"");
    assert_eq!(CurrencyCode::Nok.symbol(), "kr");
    assert_eq!(CurrencyCode::Nok.excel_symbol(), "\"kr\"");
    assert_eq!(CurrencyCode::Nzd.symbol(), "NZ$");
    assert_eq!(CurrencyCode::Nzd.excel_symbol(), "\"NZ$\"");
    assert_eq!(CurrencyCode::Inr.symbol(), "₹");
    assert_eq!(CurrencyCode::Inr.excel_symbol(), "\"₹\"");
    assert_eq!(CurrencyCode::Brl.symbol(), "R$");
    assert_eq!(CurrencyCode::Brl.excel_symbol(), "\"R$\"");
}

#[test]
fn test_scenario_8_reject_currency_on_non_currency_presets() {
    // Column rejection
    let mut table = sample_table();
    table.columns[0] = table.columns[0]
        .clone()
        .with_format(Some(FormatPreset::Percentage))
        .with_currency(Some(CurrencyCode::Usd));
    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::InvalidCurrencyForPreset {
            preset: FormatPreset::Percentage,
            currency: CurrencyCode::Usd,
            ..
        }
    ));

    // Row rejection
    let mut table = sample_table();
    table.rows[0] = table.rows[0]
        .clone()
        .with_format(Some(FormatPreset::Date))
        .with_currency(Some(CurrencyCode::Eur));
    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::InvalidCurrencyForPreset {
            preset: FormatPreset::Date,
            currency: CurrencyCode::Eur,
            ..
        }
    ));

    // Cell rejection
    let mut table = sample_table();
    table.rows[0] = table.rows[0].clone().with_cell(
        "col_1",
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(10.0)),
            format: Some(FormatPreset::Number),
            currency: Some(CurrencyCode::Gbp),
            ..Default::default()
        }),
    );
    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::InvalidCurrencyForPreset {
            preset: FormatPreset::Number,
            currency: CurrencyCode::Gbp,
            ..
        }
    ));
}

#[test]
fn test_scenario_9_reject_invalid_currency_serde() {
    let json_data = r#"{
        "id": "Test",
        "title": "Test",
        "currency": "bitcoin",
        "columns": [{ "kind": "data", "id": "c1" }],
        "rows": [{ "kind": "data", "id": "r1" }]
    }"#;
    let err = serde_json::from_str::<TableSpec>(json_data).unwrap_err();
    assert!(err.to_string().contains("unknown variant"));
}

#[test]
fn test_scenario_11_table_subtitle_validation() {
    // Empty subtitle
    let table = sample_table().with_subtitle("");
    assert!(matches!(
        table.validate().unwrap_err(),
        ModelError::EmptyTableSubtitle { .. }
    ));

    // Whitespace subtitle
    let table = sample_table().with_subtitle("   \t\n  ");
    assert!(matches!(
        table.validate().unwrap_err(),
        ModelError::EmptyTableSubtitle { .. }
    ));

    // Multi-line subtitle with empty/whitespace line
    let table = sample_table().with_subtitles(["Valid line", "   "]);
    assert!(matches!(
        table.validate().unwrap_err(),
        ModelError::EmptyTableSubtitle { .. }
    ));

    // Valid single and multi-line subtitles
    let table = sample_table().with_subtitle("($ in thousands)");
    assert!(table.validate().is_ok());
    assert_eq!(table.subtitles, vec!["($ in thousands)".to_string()]);

    let table_multi = sample_table().with_subtitles(["($ in Millions)", "Audited FY22-FY24"]);
    assert!(table_multi.validate().is_ok());
    assert_eq!(
        table_multi.subtitles,
        vec![
            "($ in Millions)".to_string(),
            "Audited FY22-FY24".to_string()
        ]
    );

    // Empty subtitles omitted when serialized
    let empty_json = serde_json::to_value(sample_table()).unwrap();
    assert!(empty_json.get("subtitles").is_none());
}

#[test]
fn test_scenario_12_reject_precision_exceeding_max_bounds() {
    // Column with decimals > 14
    let mut table = sample_table();
    table.columns[0] = table.columns[0].clone().with_decimals(Some(15));
    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::PrecisionOutOfBounds {
            decimals: 15,
            max: 14,
            ..
        }
    ));

    // Row with decimals > 14
    let mut table = sample_table();
    table.rows[0] = table.rows[0].clone().with_decimals(Some(18));
    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::PrecisionOutOfBounds {
            decimals: 18,
            max: 14,
            ..
        }
    ));

    // Cell with decimals > 14
    let mut table = sample_table();
    table.rows[0] = table.rows[0].clone().with_cell(
        "col_1",
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(1.23)),
            decimals: Some(15),
            ..Default::default()
        }),
    );
    let err = table.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::PrecisionOutOfBounds {
            decimals: 15,
            max: 14,
            ..
        }
    ));
}

#[test]
fn test_scenario_13_table_collapsible_serde() {
    // 1. Default table has collapsible == false and omits field from JSON
    let table = TableSpec::new("T1", "Table 1");
    assert!(!table.collapsible);

    let serialized = serde_json::to_string(&table).unwrap();
    assert!(
        !serialized.contains("collapsible"),
        "collapsible: false should be skipped during serialization"
    );

    // 2. Deserializing JSON without collapsible defaults to false
    let deserialized: TableSpec = serde_json::from_str(&serialized).unwrap();
    assert!(!deserialized.collapsible);

    // 3. Builder method with_collapsible(true) sets field
    let collapsible_table = table.with_collapsible(true);
    assert!(collapsible_table.collapsible);

    // 4. Serializing collapsible: true includes the field
    let coll_json = serde_json::to_string(&collapsible_table).unwrap();
    assert!(
        coll_json.contains(r#""collapsible":true"#),
        "collapsible: true must be present in JSON"
    );

    // 5. Deserializing JSON with "collapsible": true yields collapsible == true
    let deserialized_coll: TableSpec = serde_json::from_str(&coll_json).unwrap();
    assert!(deserialized_coll.collapsible);
}

#[test]
fn test_scenario_14_band_lane_serde_and_pass1_validation() {
    use f8_core::compiler::{Compiler, CompilerError, ErrorDiagnostic};
    use f8_core::model::{DEFAULT_HORIZONTAL_TABLE_GAP, DEFAULT_VERTICAL_TABLE_GAP};

    assert_eq!(DEFAULT_VERTICAL_TABLE_GAP, 2);
    assert_eq!(DEFAULT_HORIZONTAL_TABLE_GAP, 1);

    // 1. Canonical BandSpec/LaneSpec serde omits None gaps and preserves Some(0) / Some(N)
    let sheet = SheetSpec {
        name: "Dashboard".to_string(),
        tab_color: None,
        freeze_panes: None,
        show_gridlines: false,
        layout: Default::default(),
        print: None,
        bands: vec![
            BandSpec::new([
                LaneSpec::new(["TL", "BL"]).with_table_gap(0),
                LaneSpec::new(["TR", "BR"]).with_table_gap(3),
            ])
            .with_lane_gap(0),
            BandSpec::new([LaneSpec::new(["M1", "M2"]).with_table_gap(1)]).with_gap(0),
            BandSpec::single("Footer").with_gap(4),
        ],
    };
    let manifest = ProjectManifest {
        model_name: "BandSerde".to_string(),
        theme: Default::default(),
        sheets: vec![
            sheet,
            SheetSpec {
                name: "Empty".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: false,
                layout: Default::default(),
                print: None,
                bands: vec![],
            },
        ],
    };
    assert!(manifest.validate().is_ok());

    let serialized = serde_json::to_string(&manifest).unwrap();
    let roundtripped: ProjectManifest = serde_json::from_str(&serialized).unwrap();
    assert_eq!(roundtripped, manifest);

    // Default None gap fields are omitted during serialization
    let minimal_band_json = serde_json::to_string(&BandSpec::single("T1")).unwrap();
    assert_eq!(minimal_band_json, r#"{"lanes":[{"tables":["T1"]}]}"#);

    let make_manifest = |sheets: Vec<SheetSpec>| ProjectManifest {
        model_name: "Invalid".to_string(),
        theme: Default::default(),
        sheets,
    };
    let sheet_with_bands = |name: &str, bands: Vec<BandSpec>| SheetSpec {
        name: name.to_string(),
        tab_color: None,
        freeze_panes: None,
        show_gridlines: false,
        layout: Default::default(),
        print: None,
        bands,
    };

    // 2. (a) Empty band
    let empty_band_manifest =
        make_manifest(vec![sheet_with_bands("S1", vec![BandSpec::new(vec![])])]);
    let err = empty_band_manifest.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::EmptyBand { ref sheet, band_index: 0 } if sheet == "S1"
    ));
    assert!(matches!(
        CompilerError::Model(err).diagnostic(),
        ErrorDiagnostic::SpecificationError { table: None, .. }
    ));

    // 3. (b) Empty lane
    let empty_lane_manifest = make_manifest(vec![sheet_with_bands(
        "S1",
        vec![BandSpec::new([
            LaneSpec::new(["T1"]),
            LaneSpec::new(Vec::<&str>::new()),
        ])],
    )]);
    let err = empty_lane_manifest.validate().unwrap_err();
    assert!(matches!(
        err,
        ModelError::EmptyLane {
            ref sheet,
            band_index: 0,
            lane_index: 1,
        } if sheet == "S1"
    ));
    assert!(matches!(
        CompilerError::Model(err).diagnostic(),
        ErrorDiagnostic::SpecificationError { table: None, .. }
    ));

    // 4. (c) Band 0 with gap (both Some(0) and Some(2))
    for bad_gap in [0_u32, 2] {
        let m = make_manifest(vec![sheet_with_bands(
            "S1",
            vec![BandSpec::single("T1").with_gap(bad_gap)],
        )]);
        let err = m.validate().unwrap_err();
        assert!(matches!(
            err,
            ModelError::InvalidFirstBandGap { ref sheet, gap } if sheet == "S1" && gap == bad_gap
        ));
        assert!(matches!(
            CompilerError::Model(err).diagnostic(),
            ErrorDiagnostic::SpecificationError { table: None, .. }
        ));
    }

    // 5. (d) 1-lane band with lane_gap (Some(0) and Some(1))
    for bad_lane_gap in [0_u32, 1] {
        let m = make_manifest(vec![sheet_with_bands(
            "S1",
            vec![
                BandSpec::single("T0"),
                BandSpec::single("T1").with_lane_gap(bad_lane_gap),
            ],
        )]);
        let err = m.validate().unwrap_err();
        assert!(matches!(
            err,
            ModelError::InvalidSingleLaneGap {
                ref sheet,
                band_index: 1,
                lane_gap,
            } if sheet == "S1" && lane_gap == bad_lane_gap
        ));
        assert!(matches!(
            CompilerError::Model(err).diagnostic(),
            ErrorDiagnostic::SpecificationError { table: None, .. }
        ));
    }

    // 6. (e) 1-table lane with table_gap (Some(0) and Some(2))
    for bad_table_gap in [0_u32, 2] {
        let m = make_manifest(vec![sheet_with_bands(
            "S1",
            vec![BandSpec::new([
                LaneSpec::new(["T1"]),
                LaneSpec::new(["T2"]).with_table_gap(bad_table_gap),
            ])],
        )]);
        let err = m.validate().unwrap_err();
        assert!(matches!(
            err,
            ModelError::InvalidSingleTableGap {
                ref sheet,
                band_index: 0,
                lane_index: 1,
                table_gap,
            } if sheet == "S1" && table_gap == bad_table_gap
        ));
        assert!(matches!(
            CompilerError::Model(err).diagnostic(),
            ErrorDiagnostic::SpecificationError { table: None, .. }
        ));
    }

    // 7. (f) Duplicate TableId: same-sheet (same lane & cross-band) and cross-sheet
    let dup_same_sheet = make_manifest(vec![sheet_with_bands(
        "S1",
        vec![BandSpec::single("Dup"), BandSpec::single("Dup")],
    )]);
    let err_same = dup_same_sheet.validate().unwrap_err();
    assert!(matches!(
        err_same,
        ModelError::DuplicateSheetTable {
            ref table,
            ref first_sheet,
            ref second_sheet,
        } if table.as_str() == "Dup" && first_sheet == "S1" && second_sheet == "S1"
    ));
    assert!(matches!(
        CompilerError::Model(err_same).diagnostic(),
        ErrorDiagnostic::SpecificationError { table: Some(ref t), .. } if t == "Dup"
    ));

    let dup_cross_sheet = make_manifest(vec![
        sheet_with_bands("SheetA", vec![BandSpec::single("Shared")]),
        sheet_with_bands("SheetB", vec![BandSpec::single("Shared")]),
    ]);
    let err_cross = Compiler::compile(&dup_cross_sheet, &[sample_table()]).unwrap_err();
    assert!(matches!(
        err_cross,
        CompilerError::Model(ModelError::DuplicateSheetTable {
            ref table,
            ref first_sheet,
            ref second_sheet,
        }) if table.as_str() == "Shared" && first_sheet == "SheetA" && second_sheet == "SheetB"
    ));
    assert!(matches!(
        err_cross.diagnostic(),
        ErrorDiagnostic::SpecificationError { table: Some(ref t), .. } if t == "Shared"
    ));

    // 8. (g) Legacy SheetSpec.tables and TableSpec.placement rejected via deny_unknown_fields
    let legacy_sheet_json = r#"{
        "model_name": "Legacy",
        "sheets": [{ "name": "S1", "tables": ["T1"] }]
    }"#;
    let legacy_sheet_err = serde_json::from_str::<ProjectManifest>(legacy_sheet_json).unwrap_err();
    assert!(
        legacy_sheet_err
            .to_string()
            .contains("unknown field `tables`")
    );

    let legacy_table_json = r#"{
        "id": "T1",
        "title": "T1",
        "placement": { "kind": "stack", "gap": 2 },
        "columns": [{ "kind": "data", "id": "c1" }],
        "rows": [{ "kind": "data", "id": "r1" }]
    }"#;
    let legacy_table_err = serde_json::from_str::<TableSpec>(legacy_table_json).unwrap_err();
    assert!(
        legacy_table_err
            .to_string()
            .contains("unknown field `placement`")
    );

    // 9. (h) Unknown fields rejected on SheetSpec, BandSpec, LaneSpec, and TableSpec
    assert!(
        serde_json::from_str::<SheetSpec>(r#"{ "name": "S1", "bands": [], "bogus_sheet": true }"#)
            .unwrap_err()
            .to_string()
            .contains("unknown field `bogus_sheet`")
    );
    assert!(
        serde_json::from_str::<BandSpec>(r#"{ "lanes": [{ "tables": ["T1"] }], "bogus_band": 1 }"#)
            .unwrap_err()
            .to_string()
            .contains("unknown field `bogus_band`")
    );
    assert!(
        serde_json::from_str::<LaneSpec>(r#"{ "tables": ["T1"], "bogus_lane": 1 }"#)
            .unwrap_err()
            .to_string()
            .contains("unknown field `bogus_lane`")
    );
    assert!(
        serde_json::from_str::<TableSpec>(
            r#"{
                "id": "T1",
                "title": "T1",
                "bogus_table": true,
                "columns": [{ "kind": "data", "id": "c1" }],
                "rows": [{ "kind": "data", "id": "r1" }]
            }"#
        )
        .unwrap_err()
        .to_string()
        .contains("unknown field `bogus_table`")
    );
}

#[test]
fn test_detailed_cell_input_rejects_unknown_source_field() {
    let json_data = r#"{
        "value": 100.0,
        "source": { "doc": "10-K" }
    }"#;
    let result: Result<DetailedCellInput, _> = serde_json::from_str(json_data);
    assert!(
        result.is_err(),
        "DetailedCellInput must reject unknown 'source' field due to deny_unknown_fields"
    );
    let err_msg = result.unwrap_err().to_string();
    assert!(err_msg.contains("unknown field `source`"));
}

#[test]
fn test_manifest_sheet_name_and_option_invariants_rejected() {
    let make_manifest = |sheet: SheetSpec| ProjectManifest {
        model_name: "Test".to_string(),
        theme: Default::default(),
        sheets: vec![sheet],
    };

    let base_sheet = |name: &str| SheetSpec {
        name: name.to_string(),
        tab_color: None,
        freeze_panes: None,
        show_gridlines: true,
        layout: Default::default(),
        print: None,
        bands: SheetSpec::stacked_bands([TableId::from("T1")]),
    };

    for invalid_name in [
        "",
        "A_sheet_name_that_exceeds_31_chr",
        "Bad:Name",
        "Bad\\Name",
        "Bad/Name",
        "Bad?Name",
        "Bad*Name",
        "Bad[Name",
        "Bad]Name",
        "'LeadingQuote",
        "TrailingQuote'",
        "History",
        "history",
    ] {
        let err = make_manifest(base_sheet(invalid_name))
            .validate()
            .unwrap_err();
        assert!(
            matches!(err, ModelError::InvalidSheetName { ref sheet, .. } if sheet == invalid_name),
            "expected InvalidSheetName for {invalid_name:?}, got {err:?}"
        );
    }

    // Valid sheet with internal single quote and spaces is allowed
    assert!(
        make_manifest(base_sheet("John's Cash Flow"))
            .validate()
            .is_ok()
    );

    // UTF-16 code unit boundary (31 UTF-16 units max: surrogate pairs count as 2 units)
    assert!(
        make_manifest(base_sheet(&"€".repeat(31)))
            .validate()
            .is_ok(),
        "31 BMP chars (93 UTF-8 bytes, 31 UTF-16 units) must be valid"
    );
    assert!(
        make_manifest(base_sheet(&format!("{}A", "😀".repeat(15))))
            .validate()
            .is_ok(),
        "15 astral chars + 'A' (31 UTF-16 units) must be valid"
    );
    let astral_32 = "😀".repeat(16);
    assert!(matches!(
        make_manifest(base_sheet(&astral_32)).validate().unwrap_err(),
        ModelError::InvalidSheetName { ref sheet, .. } if sheet == &astral_32
    ));

    // Empty manifest.sheets rejected
    let empty_sheets_manifest = ProjectManifest {
        model_name: "EmptySheets".to_string(),
        theme: Default::default(),
        sheets: vec![],
    };
    assert!(
        empty_sheets_manifest.validate().is_err(),
        "empty manifest.sheets must fail validation"
    );

    // Case-insensitive duplicate sheet names rejected
    let dup_manifest = ProjectManifest {
        model_name: "Test".to_string(),
        theme: Default::default(),
        sheets: vec![base_sheet("Sheet1"), base_sheet("sheet1")],
    };
    let dup_err = dup_manifest.validate().unwrap_err();
    assert!(matches!(
        dup_err,
        ModelError::DuplicateSheetName { ref sheet } if sheet == "sheet1"
    ));

    // Invalid tab_color hex rejected in Pass 1
    for bad_color in ["navy", "#GGG", "#12345", "1B365D"] {
        let mut sheet = base_sheet("Model");
        sheet.tab_color = Some(bad_color.to_string());
        let err = make_manifest(sheet).validate().unwrap_err();
        assert!(
            matches!(
                err,
                ModelError::InvalidSheetTabColor { ref sheet, ref color }
                    if sheet == "Model" && color == bad_color
            ),
            "expected InvalidSheetTabColor for {bad_color}, got {err:?}"
        );
    }

    // Out-of-bounds freeze_panes rejected in Pass 1
    for (row, col) in [(1_048_576, 0), (0, 16_384), (0, 70_000)] {
        let mut sheet = base_sheet("Model");
        sheet.freeze_panes = Some(FreezePanes { row, col });
        let err = make_manifest(sheet).validate().unwrap_err();
        assert!(
            matches!(
                err,
                ModelError::InvalidFreezePanes {
                    ref sheet,
                    row: r,
                    col: c,
                    ..
                } if sheet == "Model" && r == row && c == col
            ),
            "expected InvalidFreezePanes for ({row}, {col}), got {err:?}"
        );
    }
}

#[test]
fn test_table_id_and_finite_cell_number_invariants_rejected() {
    let make_table = |id: &str| {
        let mut t = TableSpec::new(id, "Title");
        t.columns.push(ColumnSpec::new("c1"));
        t.rows.push(RowSpec::new("r1").with_cell("c1", 1.0));
        t
    };

    for bad_id in [
        "",
        "Income Statement",
        "123",
        "1e5",
        "2E10",
        "TRUE",
        "FALSE",
        "_",
    ] {
        let err = make_table(bad_id).validate().unwrap_err();
        assert!(
            matches!(err, ModelError::InvalidTableId { ref table } if table.as_str() == bad_id),
            "expected InvalidTableId for {bad_id:?}, got {err:?}"
        );
    }

    for valid_id in ["IncomeStatement", "3Statement", "_internal", "T_1"] {
        assert!(
            make_table(valid_id).validate().is_ok(),
            "expected valid TableId for {valid_id:?}"
        );
    }

    for non_finite in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut t1 = make_table("T1");
        t1.rows = vec![
            RowSpec::new("r1")
                .with_cell("c1", CellInput::Literal(ValueLiteral::Number(non_finite))),
        ];
        let err1 = t1.validate().unwrap_err();
        assert!(matches!(
            err1,
            ModelError::NonFiniteCellNumber {
                ref table,
                ref row,
                ref column,
                ..
            } if table.as_str() == "T1" && row.as_str() == "r1" && column.as_str() == "c1"
        ));

        let mut t2 = make_table("T1");
        t2.rows = vec![RowSpec::new("r1").with_cell(
            "c1",
            CellInput::Detailed(DetailedCellInput {
                value: Some(ValueLiteral::Number(non_finite)),
                ..Default::default()
            }),
        )];
        let err2 = t2.validate().unwrap_err();
        assert!(matches!(err2, ModelError::NonFiniteCellNumber { .. }));
    }

    // Empty or whitespace-only RowId and ColId rejected in Pass 1
    for bad_axis_id in ["", "   ", "\t\n"] {
        let mut bad_col_tbl = TableSpec::new("T1", "Title");
        bad_col_tbl.columns.push(ColumnSpec::new(bad_axis_id));
        bad_col_tbl
            .rows
            .push(RowSpec::new("r1").with_cell(bad_axis_id, 1.0));
        assert!(
            bad_col_tbl.validate().is_err(),
            "expected empty/whitespace ColId {bad_axis_id:?} to fail validation"
        );

        let mut bad_row_tbl = TableSpec::new("T1", "Title");
        bad_row_tbl.columns.push(ColumnSpec::new("c1"));
        bad_row_tbl
            .rows
            .push(RowSpec::new(bad_axis_id).with_cell("c1", 1.0));
        assert!(
            bad_row_tbl.validate().is_err(),
            "expected empty/whitespace RowId {bad_axis_id:?} to fail validation"
        );
    }

    // Cross-table DuplicateTableId rejected across Compiler entrypoints and theme validated uniformly
    let manifest = ProjectManifest {
        model_name: "DupModel".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "Sheet1".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: true,
            layout: Default::default(),
            print: None,
            bands: SheetSpec::stacked_bands([TableId::from("T1")]),
        }],
    };
    let mut dup_a = make_table("T1");
    dup_a.rows = vec![RowSpec::new("r1").with_cell("c1", 1.0)];
    let mut dup_b = make_table("T1");
    dup_b.rows = vec![RowSpec::new("r2").with_cell("c1", 2.0)];
    let dup_err = f8_core::compiler::Compiler::compile(&manifest, &[dup_a, dup_b]).unwrap_err();
    assert!(
        matches!(
            dup_err,
            f8_core::compiler::CompilerError::Model(ModelError::DuplicateTableId { ref table })
                if table.as_str() == "T1"
        ),
        "expected DuplicateTableId, got {dup_err:?}"
    );

    let bad_theme_manifest = ProjectManifest {
        model_name: "BadTheme".to_string(),
        theme: f8_core::model::ThemeSpec::Name("nonexistent_theme".to_string()),
        sheets: manifest.sheets.clone(),
    };
    assert!(matches!(
        f8_core::compiler::Compiler::evaluate(&bad_theme_manifest, &[make_table("T1")])
            .unwrap_err(),
        f8_core::compiler::CompilerError::Model(ModelError::ThemeNotFound { .. })
    ));

    // ValueLiteral::Display normalizes -0.0 to "0"
    assert_eq!(ValueLiteral::Number(-0.0).to_string(), "0");
}

#[test]
fn test_detailed_cell_explicit_null_value_serde_and_validation() {
    use f8_core::model::Shade;

    // 1. Direct DetailedCellInput deserialization preserves explicit JSON null as Some(ValueLiteral::Null)
    let detailed: DetailedCellInput =
        serde_json::from_str(r#"{ "value": null, "note": "Excluded: NM", "shade": "none" }"#)
            .unwrap();
    assert_eq!(detailed.value, Some(ValueLiteral::Null));
    assert_eq!(detailed.note.as_deref(), Some("Excluded: NM"));
    assert_eq!(detailed.shade, Some(Shade::None));

    // 2. JSON round-trip of DetailedCellInput { value: Some(ValueLiteral::Null), .. } is lossless
    let roundtrip_json = serde_json::to_string(&detailed).unwrap();
    let roundtripped: DetailedCellInput = serde_json::from_str(&roundtrip_json).unwrap();
    assert_eq!(roundtripped, detailed);

    // 3. Untagged CellInput preserves explicit null inside Detailed objects (with and without metadata)
    let cell_with_note: CellInput =
        serde_json::from_str(r#"{ "value": null, "note": "Excluded" }"#).unwrap();
    assert_eq!(
        cell_with_note,
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Null),
            note: Some("Excluded".to_string()),
            ..Default::default()
        })
    );
    let cell_bare_obj: CellInput = serde_json::from_str(r#"{ "value": null }"#).unwrap();
    assert_eq!(
        cell_bare_obj,
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Null),
            ..Default::default()
        })
    );
    let cell_bare_null: CellInput = serde_json::from_str("null").unwrap();
    assert_eq!(cell_bare_null, CellInput::Literal(ValueLiteral::Null));

    // 4. TableSpec deserialized from JSON with explicit null + note passes Pass 1 validation
    let valid_json = r#"{
        "id": "PeerComps",
        "title": "Peer Comps",
        "columns": [
            { "kind": "data", "id": "company", "role": "descriptor", "headers": ["Company"] },
            { "kind": "data", "id": "ev_fcf", "headers": ["EV / FCF"] }
        ],
        "rows": [
            {
                "kind": "data",
                "id": "orcl",
                "cells": {
                    "company": "Oracle",
                    "ev_fcf": { "value": null, "note": "Excluded: negative FCF" }
                }
            }
        ]
    }"#;
    let valid_table: TableSpec = serde_json::from_str(valid_json).unwrap();
    assert!(valid_table.validate().is_ok());

    // 5. Absent 'value' still deserializes as None and triggers EmptyCellPayload
    let missing_json = r#"{
        "id": "PeerComps",
        "title": "Peer Comps",
        "columns": [{ "kind": "data", "id": "c1", "headers": ["C1"] }],
        "rows": [{ "kind": "data", "id": "r1", "cells": { "c1": { "note": "Missing payload" } } }]
    }"#;
    let missing_table: TableSpec = serde_json::from_str(missing_json).unwrap();
    assert!(matches!(
        missing_table.validate().unwrap_err(),
        ModelError::EmptyCellPayload { .. }
    ));

    // 6. Explicit 'value': null alongside 'expr' triggers MutuallyExclusiveCellPayload
    let conflict_json = r#"{
        "id": "PeerComps",
        "title": "Peer Comps",
        "columns": [{ "kind": "data", "id": "c1", "headers": ["C1"] }],
        "rows": [{
            "kind": "data",
            "id": "r1",
            "cells": { "c1": { "value": null, "expr": "1 + 1" } }
        }]
    }"#;
    let conflict_table: TableSpec = serde_json::from_str(conflict_json).unwrap();
    assert!(matches!(
        conflict_table.validate().unwrap_err(),
        ModelError::MutuallyExclusiveCellPayload { .. }
    ));

    // 7. Non-literal value payload still fails deserialization
    assert!(serde_json::from_str::<DetailedCellInput>(r#"{ "value": [1, 2] }"#).is_err());
    assert!(serde_json::from_str::<DetailedCellInput>(r#"{ "value": { "a": 1 } }"#).is_err());
}

#[test]
fn test_sheet_layout_spec_serde_roundtrip_and_pass1_validation() {
    use f8_core::compiler::{CompilerError, ErrorDiagnostic};
    use f8_core::model::SheetLayoutSpec;

    // 1. Omitted layout defaults to Auto and is omitted during serialization (Scenario 1)
    let default_json = r#"{
        "model_name": "DefaultLayout",
        "sheets": [
            { "name": "Summary", "bands": [{ "lanes": [{ "tables": ["T1"] }] }] }
        ]
    }"#;
    let default_manifest: ProjectManifest = serde_json::from_str(default_json).unwrap();
    assert_eq!(default_manifest.sheets[0].layout, SheetLayoutSpec::Auto);
    assert!(default_manifest.sheets[0].layout.is_default());
    assert!(default_manifest.validate().is_ok());

    let serialized_default = serde_json::to_string(&default_manifest.sheets[0]).unwrap();
    assert!(
        !serialized_default.contains("layout"),
        "Auto layout must be omitted when serialized: {serialized_default}"
    );

    // 2. Grid without col_width and Grid with explicit col_width round-trip cleanly
    let grid_json = r#"{
        "model_name": "GridLayout",
        "sheets": [
            { "name": "DefaultGrid", "layout": { "kind": "grid" }, "bands": [{ "lanes": [{ "tables": ["T1"] }] }] },
            { "name": "SizedGrid", "layout": { "kind": "grid", "col_width": 14.5 }, "bands": [{ "lanes": [{ "tables": ["T2"] }] }] },
            { "name": "MinBound", "layout": { "kind": "grid", "col_width": 1.0 }, "bands": [{ "lanes": [{ "tables": ["T3"] }] }] },
            { "name": "MaxBound", "layout": { "kind": "grid", "col_width": 255.0 }, "bands": [{ "lanes": [{ "tables": ["T4"] }] }] }
        ]
    }"#;
    let grid_manifest: ProjectManifest = serde_json::from_str(grid_json).unwrap();
    assert_eq!(grid_manifest.sheets[0].layout, SheetLayoutSpec::grid());
    assert_eq!(
        grid_manifest.sheets[1].layout,
        SheetLayoutSpec::grid_with_col_width(14.5)
    );
    assert_eq!(
        grid_manifest.sheets[2].layout,
        SheetLayoutSpec::grid_with_col_width(1.0)
    );
    assert_eq!(
        grid_manifest.sheets[3].layout,
        SheetLayoutSpec::grid_with_col_width(255.0)
    );
    assert!(grid_manifest.validate().is_ok());

    let grid_default_str = serde_json::to_string(&grid_manifest.sheets[0].layout).unwrap();
    assert_eq!(grid_default_str, r#"{"kind":"grid"}"#);
    let grid_sized_str = serde_json::to_string(&grid_manifest.sheets[1].layout).unwrap();
    assert_eq!(grid_sized_str, r#"{"kind":"grid","col_width":14.5}"#);

    // 3. Unknown fields on SheetLayoutSpec fail deserialization (#[serde(deny_unknown_fields)])
    assert!(
        serde_json::from_str::<SheetLayoutSpec>(r#"{"kind":"auto","col_width":12.0}"#).is_err()
    );
    assert!(serde_json::from_str::<SheetLayoutSpec>(r#"{"kind":"auto","extra":true}"#).is_err());
    assert!(serde_json::from_str::<SheetLayoutSpec>(r#"{"kind":"grid","extra":1}"#).is_err());
    assert!(serde_json::from_str::<SheetLayoutSpec>(r#"{"kind":"unknown"}"#).is_err());

    // 4. Pass 1 rejects out-of-bounds and non-finite col_width (Scenario 7)
    for bad_width in [
        0.0,
        0.5,
        -5.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        256.0,
    ] {
        let bad_manifest = ProjectManifest {
            model_name: "BadWidth".to_string(),
            theme: Default::default(),
            sheets: vec![SheetSpec {
                name: "Dashboard".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: false,
                layout: SheetLayoutSpec::grid_with_col_width(bad_width),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("T1")]),
            }],
        };
        let err = bad_manifest.validate().unwrap_err();
        assert!(
            matches!(err, ModelError::InvalidSheetColWidth { ref sheet, .. } if sheet == "Dashboard"),
            "Expected InvalidSheetColWidth for {bad_width:?}, got {err:?}"
        );
        let diag = CompilerError::Model(err).diagnostic();
        assert!(
            matches!(
                diag,
                ErrorDiagnostic::SpecificationError { table: None, .. }
            ),
            "Expected SpecificationError diagnostic with table: None, got {diag:?}"
        );
    }
}

#[test]
fn test_sheet_print_spec_serde_and_pass1_validation_scenario_7() {
    use f8_core::compiler::{Compiler, CompilerError, ErrorDiagnostic};
    use f8_core::model::{
        HeaderFooterSection, HeaderFooterSpec, HeaderFooterZone, MAX_EXCEL_HEADER_FOOTER_UTF16,
        MAX_EXCEL_PAGE_BREAKS, PageOrientation, PaperSize, PrintFitMode, SheetPrintSpec, Theme,
        compile_header_footer,
    };

    // 1. PaperSize codes, strings, and printable size inches * 72 pt match spec constants
    assert_eq!(PaperSize::A4.excel_code(), 9);
    assert_eq!(PaperSize::Letter.excel_code(), 1);
    assert_eq!(PaperSize::A4.to_string(), "a4");
    assert_eq!(PaperSize::Letter.to_string(), "letter");
    assert_eq!(PageOrientation::Landscape.to_string(), "landscape");
    assert_eq!(PageOrientation::Portrait.to_string(), "portrait");
    assert_eq!(PrintFitMode::FitWidth.to_string(), "fit_width");
    assert_eq!(PrintFitMode::FitPage.to_string(), "fit_page");
    assert_eq!(HeaderFooterSection::Header.to_string(), "header");
    assert_eq!(HeaderFooterSection::Footer.to_string(), "footer");
    assert_eq!(HeaderFooterZone::Left.to_string(), "left");
    assert_eq!(HeaderFooterZone::Center.to_string(), "center");
    assert_eq!(HeaderFooterZone::Right.to_string(), "right");

    let check_pt = |paper: PaperSize, orient: PageOrientation, exp_w: f64, exp_h: f64| {
        let (w_in, h_in) = paper.printable_size_inches(orient);
        let (w_pt, h_pt) = (w_in * 72.0, h_in * 72.0);
        assert!(
            (w_pt - exp_w).abs() < 0.05 && (h_pt - exp_h).abs() < 0.05,
            "{paper} {orient}: expected ~{exp_w}x{exp_h}pt, got {w_pt:.2}x{h_pt:.2}pt"
        );
    };
    check_pt(PaperSize::A4, PageOrientation::Landscape, 784.3, 508.9);
    check_pt(PaperSize::Letter, PageOrientation::Landscape, 734.4, 525.6);
    check_pt(PaperSize::A4, PageOrientation::Portrait, 537.7, 755.5);
    check_pt(PaperSize::Letter, PageOrientation::Portrait, 554.4, 705.6);

    // 2. Serde defaults and round-trip (print omitted when None, page_break_before omitted when false)
    let min_json = r#"{
        "model_name": "PrintSerde",
        "sheets": [
            {
                "name": "NoPrint",
                "bands": [{ "lanes": [{ "tables": ["T1"] }] }]
            },
            {
                "name": "WithPrint",
                "print": { "paper_size": "a4" },
                "bands": [
                    { "lanes": [{ "tables": ["T2"] }] },
                    { "page_break_before": true, "lanes": [{ "tables": ["T3"] }] }
                ]
            }
        ]
    }"#;
    let parsed: ProjectManifest = serde_json::from_str(min_json).unwrap();
    assert!(parsed.validate().is_ok());
    assert_eq!(parsed.sheets[0].print, None);
    assert!(!parsed.sheets[0].bands[0].page_break_before);
    let expected_default_print = SheetPrintSpec {
        paper_size: PaperSize::A4,
        orientation: PageOrientation::Landscape,
        fit: PrintFitMode::FitWidth,
        center_horizontally: true,
        header: None,
        footer: None,
    };
    assert_eq!(parsed.sheets[1].print, Some(expected_default_print.clone()));
    assert!(!parsed.sheets[1].bands[0].page_break_before);
    assert!(parsed.sheets[1].bands[1].page_break_before);

    let no_print_json = serde_json::to_string(&parsed.sheets[0]).unwrap();
    assert!(!no_print_json.contains("print"));
    assert!(!no_print_json.contains("page_break_before"));

    let with_print_json = serde_json::to_string(&parsed.sheets[1]).unwrap();
    assert!(with_print_json.contains(r#""page_break_before":true"#));
    let roundtripped: SheetSpec = serde_json::from_str(&with_print_json).unwrap();
    assert_eq!(roundtripped, parsed.sheets[1]);

    // 3. Unknown fields & missing required paper_size fail serde strictly
    assert!(serde_json::from_str::<SheetPrintSpec>(r#"{}"#).is_err());
    assert!(serde_json::from_str::<SheetPrintSpec>(r#"{"paper_size":"a3"}"#).is_err());
    assert!(serde_json::from_str::<SheetPrintSpec>(r#"{"paper_size":"a4","scale":80}"#).is_err());
    assert!(serde_json::from_str::<HeaderFooterSpec>(r#"{"left":"A","extra":"B"}"#).is_err());
    assert!(
        serde_json::from_str::<BandSpec>(
            r#"{"lanes":[{"tables":["T1"]}],"page_break_after":true}"#
        )
        .is_err()
    );

    let make_manifest = |model_name: &str,
                         print: Option<SheetPrintSpec>,
                         bands: Vec<BandSpec>|
     -> ProjectManifest {
        ProjectManifest {
            model_name: model_name.to_string(),
            theme: Default::default(),
            sheets: vec![SheetSpec {
                name: "Summary".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: false,
                layout: Default::default(),
                print,
                bands,
            }],
        }
    };

    let assert_spec_diag = |err: ModelError| {
        let diag = CompilerError::Model(err).diagnostic();
        assert!(
            matches!(
                diag,
                ErrorDiagnostic::SpecificationError { table: None, .. }
            ),
            "Expected SpecificationError with table: None, got {diag:?}"
        );
    };

    // 4. Band 0 with page_break_before = true -> InvalidFirstBandPageBreak
    let err = make_manifest(
        "M",
        Some(SheetPrintSpec::new(PaperSize::A4)),
        vec![BandSpec::single("T1").with_page_break_before(true)],
    )
    .validate()
    .unwrap_err();
    assert!(
        matches!(err, ModelError::InvalidFirstBandPageBreak { ref sheet } if sheet == "Summary")
    );
    assert_spec_diag(err);

    // 5. page_break_before without sheet.print -> PageBreakWithoutPrint
    let err = make_manifest(
        "M",
        None,
        vec![
            BandSpec::single("T1"),
            BandSpec::single("T2").with_page_break_before(true),
        ],
    )
    .validate()
    .unwrap_err();
    assert!(matches!(
        err,
        ModelError::PageBreakWithoutPrint { ref sheet, band_index: 1 } if sheet == "Summary"
    ));
    assert_spec_diag(err);

    // 6. page_break_before with fit_page -> PageBreakWithFitPage
    let mut fit_page_print = SheetPrintSpec::new(PaperSize::Letter);
    fit_page_print.fit = PrintFitMode::FitPage;
    let err = make_manifest(
        "M",
        Some(fit_page_print),
        vec![
            BandSpec::single("T1"),
            BandSpec::single("T2").with_page_break_before(true),
        ],
    )
    .validate()
    .unwrap_err();
    assert!(matches!(
        err,
        ModelError::PageBreakWithFitPage { ref sheet, band_index: 1 } if sheet == "Summary"
    ));
    assert_spec_diag(err);

    // 7. Page break ceiling: 1023 succeeds, 1024 fails with TooManyPageBreaks
    let make_many_bands = |break_count: usize| -> Vec<BandSpec> {
        let mut bands = Vec::with_capacity(break_count + 1);
        bands.push(BandSpec::single("T0"));
        for i in 1..=break_count {
            bands.push(BandSpec::single(format!("T{i}")).with_page_break_before(true));
        }
        bands
    };
    assert!(
        make_manifest(
            "M",
            Some(SheetPrintSpec::new(PaperSize::A4)),
            make_many_bands(MAX_EXCEL_PAGE_BREAKS),
        )
        .validate()
        .is_ok()
    );
    let err = make_manifest(
        "M",
        Some(SheetPrintSpec::new(PaperSize::A4)),
        make_many_bands(MAX_EXCEL_PAGE_BREAKS + 1),
    )
    .validate()
    .unwrap_err();
    assert!(matches!(
        err,
        ModelError::TooManyPageBreaks {
            ref sheet,
            count,
            max
        } if sheet == "Summary" && count == MAX_EXCEL_PAGE_BREAKS + 1 && max == MAX_EXCEL_PAGE_BREAKS
    ));
    assert_spec_diag(err);

    // 8. Empty HeaderFooterSpec -> EmptyPrintHeaderFooter
    let mut empty_hdr = SheetPrintSpec::new(PaperSize::A4);
    empty_hdr.header = Some(HeaderFooterSpec::default());
    let err = make_manifest("M", Some(empty_hdr), vec![BandSpec::single("T1")])
        .validate()
        .unwrap_err();
    assert!(matches!(
        err,
        ModelError::EmptyPrintHeaderFooter {
            ref sheet,
            section: HeaderFooterSection::Header
        } if sheet == "Summary"
    ));
    assert_spec_diag(err);

    // 9. Invalid header/footer zones (empty, whitespace, unknown/unmatched braces, controls,
    //    {model} smuggling of empty/whitespace/control/macro, and cross-boundary A&{model})
    let invalid_zone_cases: &[(&str, &str)] = &[
        ("Acme", ""),
        ("Acme", "   "),
        ("   ", "{model}"),
        ("", "{model}"),
        ("Acme", "Line 1\nLine 2"),
        ("Acme", "Tab\there"),
        ("Acme", "CR\rhere"),
        ("Acme", "Nul\0here"),
        ("Acme\nCorp", "{model}"),
        ("Acme\rCorp", "{model}"),
        ("Acme\tCorp", "{model}"),
        ("Acme", "Bad {foo}"),
        ("Acme", "Empty {}"),
        ("Acme", "Unclosed {page"),
        ("Acme", "Unmatched page}"),
        ("Acme", "Nested {a{b}"),
        ("Acme", "Macro &[Page]"),
        ("Acme", "Macro &[Tab]"),
        ("Acme", "Macro &[Date]"),
        ("Acme", "Macro &[File]"),
        ("Acme", "Macro &[Path]"),
        ("Acme", "Macro &[Time]"),
        ("Acme", "Macro &[Pages]"),
        ("Acme", "Macro &[Picture]"),
        ("Acme &[Pages] Co", "{model}"),
        ("[Page] Report", "A&{model}"),
        ("[Tab] Sheet", "X&{model}"),
    ];
    for &(model_name, zone_text) in invalid_zone_cases {
        let mut p = SheetPrintSpec::new(PaperSize::A4);
        p.footer = Some(HeaderFooterSpec {
            left: None,
            center: Some(zone_text.to_string()),
            right: None,
        });
        let err = make_manifest(model_name, Some(p), vec![BandSpec::single("T1")])
            .validate()
            .unwrap_err();
        assert!(
            matches!(
                err,
                ModelError::InvalidPrintHeaderFooterZone {
                    ref sheet,
                    section: HeaderFooterSection::Footer,
                    zone: HeaderFooterZone::Center,
                    ..
                } if sheet == "Summary"
            ),
            "Expected InvalidPrintHeaderFooterZone for model={model_name:?}, zone={zone_text:?}, got {err:?}"
        );
        assert_spec_diag(err);
    }

    // 10. Invalid theme font_family with header/footer -> InvalidPrintThemeFont
    //     (while a sheet without header/footer does not fail print theme font validation)
    for bad_font in ["", "   ", "Aptos\"Bad", "Aptos,Bold", "A&B", "Aptos\n"] {
        let mut bad_theme = Theme::corporate_navy();
        bad_theme.typography.font_family = bad_font.to_string();

        let no_hf = make_manifest(
            "Acme",
            Some(SheetPrintSpec::new(PaperSize::A4)),
            vec![BandSpec::single("T1")],
        );
        assert!(no_hf.validate_print_with_theme(&bad_theme).is_ok());

        let mut with_hf = SheetPrintSpec::new(PaperSize::A4);
        with_hf.header = Some(HeaderFooterSpec {
            left: Some("{model}".to_string()),
            center: None,
            right: None,
        });
        let err = make_manifest("Acme", Some(with_hf), vec![BandSpec::single("T1")])
            .validate_print_with_theme(&bad_theme)
            .unwrap_err();
        assert!(
            matches!(
                err,
                ModelError::InvalidPrintThemeFont { ref sheet, .. } if sheet == "Summary"
            ),
            "Expected InvalidPrintThemeFont for font={bad_font:?}, got {err:?}"
        );
        assert_spec_diag(err);
    }

    // 11. Invalid subtitle color passed to compile_header_footer -> InvalidThemeColor
    let mut bad_color_theme = Theme::corporate_navy();
    bad_color_theme.palette.table_subtitle_text = "not_hex".to_string();
    let err = compile_header_footer(
        "Summary",
        HeaderFooterSection::Header,
        &HeaderFooterSpec {
            left: Some("Title".to_string()),
            center: None,
            right: None,
        },
        "Acme",
        &bad_color_theme,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ModelError::InvalidThemeColor { ref field, .. } if field == "table_subtitle_text"
    ));

    // 12. Compiled header/footer UTF-16 length boundary (255 ok, 256 fails, surrogate pairs = 2 units)
    let theme = Theme::corporate_navy();
    // Prefix: &L&8&K525252&"Aptos,Regular" -> 28 UTF-16 code units
    let prefix = r#"&L&8&K525252&"Aptos,Regular""#;
    let prefix_u16 = prefix.encode_utf16().count();
    let exact_payload = "A".repeat(MAX_EXCEL_HEADER_FOOTER_UTF16 - prefix_u16);
    let ok_compiled = compile_header_footer(
        "Summary",
        HeaderFooterSection::Header,
        &HeaderFooterSpec {
            left: Some(exact_payload),
            center: None,
            right: None,
        },
        "Acme",
        &theme,
    )
    .unwrap();
    assert_eq!(
        ok_compiled.encode_utf16().count(),
        MAX_EXCEL_HEADER_FOOTER_UTF16
    );

    // Adding 1 ASCII char or using a 2-unit emoji at 254+2=256 fails
    let over_payload = "A".repeat(MAX_EXCEL_HEADER_FOOTER_UTF16 - prefix_u16 + 1);
    let err = compile_header_footer(
        "Summary",
        HeaderFooterSection::Header,
        &HeaderFooterSpec {
            left: Some(over_payload),
            center: None,
            right: None,
        },
        "Acme",
        &theme,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ModelError::PrintHeaderFooterTooLong {
            ref sheet,
            section: HeaderFooterSection::Header,
            utf16_len: 256,
            max: 255
        } if sheet == "Summary"
    ));
    assert_spec_diag(err);

    // Surrogate pair U+1F4C8 (📈) occupies 2 UTF-16 code units: 254 + 2 = 256 > 255
    let emoji_payload = format!(
        "{}📈",
        "A".repeat(MAX_EXCEL_HEADER_FOOTER_UTF16 - prefix_u16 - 1)
    );
    let mut emoji_print = SheetPrintSpec::new(PaperSize::A4);
    emoji_print.footer = Some(HeaderFooterSpec {
        left: Some(emoji_payload),
        center: None,
        right: None,
    });
    let mut dummy_tbl = TableSpec::new("T1", "T1");
    dummy_tbl.columns.push(ColumnSpec::new("c1"));
    dummy_tbl.rows.push(RowSpec::new("r1").with_cell("c1", 1.0));
    let emoji_manifest = make_manifest("Acme", Some(emoji_print), vec![BandSpec::single("T1")]);
    let compile_err = Compiler::compile(&emoji_manifest, &[dummy_tbl]).unwrap_err();
    assert!(matches!(
        compile_err,
        CompilerError::Model(ModelError::PrintHeaderFooterTooLong {
            section: HeaderFooterSection::Footer,
            utf16_len: 256,
            max: 255,
            ..
        })
    ));

    // 13. Exact header/footer compilation output with 3-digit, 6-digit, and 8-digit theme hex colors
    let compiled_hdr = compile_header_footer(
        "Summary",
        HeaderFooterSection::Header,
        &HeaderFooterSpec {
            left: Some("{model}".to_string()),
            center: Some("2026 Forecast {{Rev}}".to_string()),
            right: Some("{sheet}".to_string()),
        },
        "Acme & Co",
        &theme,
    )
    .unwrap();
    assert_eq!(
        compiled_hdr,
        r#"&L&8&K525252&"Aptos,Regular"Acme && Co&C&8&K525252&"Aptos,Regular"2026 Forecast {Rev}&R&8&K525252&"Aptos,Regular"&A"#
    );

    let mut short_hex_theme = Theme::corporate_navy();
    short_hex_theme.palette.table_subtitle_text = "#abc".to_string();
    let short_compiled = compile_header_footer(
        "Summary",
        HeaderFooterSection::Footer,
        &HeaderFooterSpec {
            left: Some("M&A Confidential".to_string()),
            center: None,
            right: Some("Page {page} of {pages} ({date})".to_string()),
        },
        "Acme",
        &short_hex_theme,
    )
    .unwrap();
    assert_eq!(
        short_compiled,
        r#"&L&8&KAABBCC&"Aptos,Regular"M&&A Confidential&R&8&KAABBCC&"Aptos,Regular"Page &P of &N (&D)"#
    );
}

#[test]
fn test_strict_deny_unknown_fields_across_all_input_and_option_schemas() {
    use f8_core::compiler::emission::EmissionOptions;
    use f8_core::model::{DataColumnSpec, DataRowSpec};

    // 1. ProjectManifest rejects unknown fields
    assert!(
        serde_json::from_str::<ProjectManifest>(
            r#"{"model_name": "M", "sheets": [], "extra": true}"#
        )
        .is_err()
    );

    // 2. FreezePanes rejects unknown fields (standalone and nested in SheetSpec)
    assert!(serde_json::from_str::<FreezePanes>(r#"{"row": 1, "col": 1, "extra": 0}"#).is_err());
    assert!(
        serde_json::from_str::<SheetSpec>(
            r#"{"name": "S", "freeze_panes": {"row": 1, "col": 1, "extra": 0}, "bands": []}"#
        )
        .is_err()
    );

    // 3. ColumnSpec (data & gutter) and standalone DataColumnSpec reject unknown fields
    assert!(serde_json::from_str::<DataColumnSpec>(r#"{"id": "c1", "header": "C1"}"#).is_err());
    assert!(
        serde_json::from_str::<ColumnSpec>(r#"{"kind": "data", "id": "c1", "header": "C1"}"#)
            .is_err()
    );
    assert!(serde_json::from_str::<ColumnSpec>(r#"{"kind": "gutter", "id": "g1"}"#).is_err());

    // 4. RowSpec (data, section_header, & gutter), DataRowSpec, and SectionHeaderRowSpec reject unknown fields
    assert!(serde_json::from_str::<DataRowSpec>(r#"{"id": "r1", "role": "measure"}"#).is_err());
    assert!(
        serde_json::from_str::<SectionHeaderRowSpec>(r#"{"title": "Sec", "style": "bold"}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<RowSpec>(r#"{"kind": "data", "id": "r1", "formula": "1 + 1"}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<RowSpec>(
            r#"{"kind": "section_header", "title": "Sec", "style": "bold"}"#
        )
        .is_err()
    );
    assert!(serde_json::from_str::<RowSpec>(r#"{"kind": "gutter", "title": "G"}"#).is_err());

    // 5. EmissionOptions rejects unknown fields (e.g. camelCase typo)
    assert!(serde_json::from_str::<EmissionOptions>(r#"{"valuesOnly": true}"#).is_err());
}

#[test]
fn test_i128_u128_deserialization_for_value_literal_cell_input_and_row_spec() {
    use serde::Deserialize;
    use serde::de::value::{Error as DeError, MapDeserializer, SeqDeserializer};

    #[derive(Clone)]
    enum TestVal {
        Bool(bool),
        U64(u64),
        Str(String),
        Bytes(Vec<u8>),
        I128(i128),
        U128(u128),
        Null,
        Seq(Vec<TestVal>),
        Map(Vec<(String, TestVal)>),
        AnyMap(Vec<(TestVal, TestVal)>),
    }

    impl<'de> serde::Deserializer<'de> for TestVal {
        type Error = DeError;

        fn deserialize_any<V: serde::de::Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, DeError> {
            match self {
                Self::Bool(b) => visitor.visit_bool(b),
                Self::U64(v) => visitor.visit_u64(v),
                Self::Str(s) => visitor.visit_string(s),
                Self::Bytes(b) => visitor.visit_byte_buf(b),
                Self::I128(v) => visitor.visit_i128(v),
                Self::U128(v) => visitor.visit_u128(v),
                Self::Null => visitor.visit_unit(),
                Self::Seq(items) => visitor.visit_seq(SeqDeserializer::new(items.into_iter())),
                Self::Map(entries) => visitor.visit_map(MapDeserializer::new(entries.into_iter())),
                Self::AnyMap(entries) => {
                    visitor.visit_map(MapDeserializer::new(entries.into_iter()))
                }
            }
        }

        fn deserialize_option<V: serde::de::Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, DeError> {
            match self {
                Self::Null => visitor.visit_none(),
                other @ (Self::Bool(_)
                | Self::U64(_)
                | Self::Str(_)
                | Self::Bytes(_)
                | Self::I128(_)
                | Self::U128(_)
                | Self::Seq(_)
                | Self::Map(_)
                | Self::AnyMap(_)) => visitor.visit_some(other),
            }
        }

        fn deserialize_enum<V: serde::de::Visitor<'de>>(
            self,
            _name: &'static str,
            _variants: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, DeError> {
            match self {
                Self::Str(s) => {
                    visitor.visit_enum(serde::de::IntoDeserializer::into_deserializer(s))
                }
                other @ (Self::Bool(_)
                | Self::U64(_)
                | Self::Bytes(_)
                | Self::I128(_)
                | Self::U128(_)
                | Self::Null
                | Self::Seq(_)
                | Self::Map(_)
                | Self::AnyMap(_)) => other.deserialize_any(visitor),
            }
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf unit unit_struct newtype_struct seq tuple tuple_struct
            map struct identifier ignored_any
        }
    }

    impl<'de> serde::de::IntoDeserializer<'de, DeError> for TestVal {
        type Deserializer = Self;

        fn into_deserializer(self) -> Self::Deserializer {
            self
        }
    }

    let pos_large: u128 = 100_000_000_000_000_000_000;
    let neg_large: i128 = -100_000_000_000_000_000_000;

    // 1. ValueLiteral accepts i128 and u128 directly.
    assert_eq!(
        ValueLiteral::deserialize(TestVal::U128(pos_large)).unwrap(),
        ValueLiteral::Number(pos_large as f64)
    );
    assert_eq!(
        ValueLiteral::deserialize(TestVal::I128(neg_large)).unwrap(),
        ValueLiteral::Number(neg_large as f64)
    );
    assert_eq!(
        ValueLiteral::deserialize(TestVal::U128(u128::MAX)).unwrap(),
        ValueLiteral::Number(u128::MAX as f64)
    );
    assert_eq!(
        ValueLiteral::deserialize(TestVal::I128(i128::MIN)).unwrap(),
        ValueLiteral::Number(i128::MIN as f64)
    );

    // 2. CellInput accepts bare i128/u128 and detailed { value: i128/u128 } without Content buffering.
    assert_eq!(
        CellInput::deserialize(TestVal::U128(pos_large)).unwrap(),
        CellInput::Literal(ValueLiteral::Number(pos_large as f64))
    );
    assert_eq!(
        CellInput::deserialize(TestVal::I128(neg_large)).unwrap(),
        CellInput::Literal(ValueLiteral::Number(neg_large as f64))
    );
    assert_eq!(
        CellInput::deserialize(TestVal::Map(vec![
            ("value".to_string(), TestVal::U128(pos_large)),
            ("note".to_string(), TestVal::Str("big".to_string())),
        ]))
        .unwrap(),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(pos_large as f64)),
            note: Some("big".to_string()),
            ..Default::default()
        })
    );
    assert_eq!(
        CellInput::deserialize(TestVal::Map(vec![(
            "value".to_string(),
            TestVal::I128(neg_large)
        )]))
        .unwrap(),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(neg_large as f64)),
            ..Default::default()
        })
    );
    assert!(CellInput::deserialize(TestVal::Seq(vec![TestVal::U128(1)])).is_err());
    let unknown_cell_err = CellInput::deserialize(TestVal::Map(vec![(
        "unknown_field".to_string(),
        TestVal::U128(1),
    )]))
    .unwrap_err()
    .to_string();
    assert!(
        unknown_cell_err.contains("unknown field"),
        "expected direct unknown field error from DetailedCellInput, got: {unknown_cell_err}"
    );

    // 3. RowSpec accepts i128/u128 cells whether `kind` is first or last.
    let cells_map = || {
        TestVal::Map(vec![
            ("c_bare_pos".to_string(), TestVal::U128(pos_large)),
            ("c_bare_neg".to_string(), TestVal::I128(neg_large)),
            (
                "c_det_pos".to_string(),
                TestVal::Map(vec![("value".to_string(), TestVal::U128(u128::MAX))]),
            ),
            (
                "c_det_neg".to_string(),
                TestVal::Map(vec![("value".to_string(), TestVal::I128(i128::MIN))]),
            ),
            (
                "c_det_null".to_string(),
                TestVal::Map(vec![
                    ("value".to_string(), TestVal::Null),
                    ("note".to_string(), TestVal::Null),
                ]),
            ),
        ])
    };

    let row_kind_first = RowSpec::deserialize(TestVal::Map(vec![
        ("kind".to_string(), TestVal::Str("data".to_string())),
        ("id".to_string(), TestVal::Str("r1".to_string())),
        ("style".to_string(), TestVal::Str("total".to_string())),
        ("highlight".to_string(), TestVal::Bool(true)),
        ("decimals".to_string(), TestVal::U64(2)),
        ("format".to_string(), TestVal::Str("currency".to_string())),
        ("currency".to_string(), TestVal::Str("usd".to_string())),
        ("expr".to_string(), TestVal::Null),
        ("cells".to_string(), cells_map()),
    ]))
    .unwrap();

    let row_kind_last = RowSpec::deserialize(TestVal::Map(vec![
        ("id".to_string(), TestVal::Str("r1".to_string())),
        ("style".to_string(), TestVal::Str("total".to_string())),
        ("highlight".to_string(), TestVal::Bool(true)),
        ("decimals".to_string(), TestVal::U64(2)),
        ("format".to_string(), TestVal::Str("currency".to_string())),
        ("currency".to_string(), TestVal::Str("usd".to_string())),
        ("expr".to_string(), TestVal::Null),
        ("cells".to_string(), cells_map()),
        ("kind".to_string(), TestVal::Str("data".to_string())),
    ]))
    .unwrap();

    assert_eq!(row_kind_first, row_kind_last);
    let RowSpec::Data(data_row) = row_kind_first else {
        panic!("expected RowSpec::Data");
    };
    assert_eq!(data_row.style, Some(SemanticStyle::Total));
    assert_eq!(
        data_row.cells.get(&ColId::from("c_bare_pos")),
        Some(&CellInput::Literal(ValueLiteral::Number(pos_large as f64)))
    );
    assert_eq!(
        data_row.cells.get(&ColId::from("c_bare_neg")),
        Some(&CellInput::Literal(ValueLiteral::Number(neg_large as f64)))
    );
    assert_eq!(
        data_row.cells.get(&ColId::from("c_det_pos")),
        Some(&CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(u128::MAX as f64)),
            ..Default::default()
        }))
    );
    assert_eq!(
        data_row.cells.get(&ColId::from("c_det_neg")),
        Some(&CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(i128::MIN as f64)),
            ..Default::default()
        }))
    );
    assert_eq!(
        data_row.cells.get(&ColId::from("c_det_null")),
        Some(&CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Null),
            ..Default::default()
        }))
    );

    // 4. Out-of-order RowSpec validation still enforces strict unknown/duplicate/missing fields.
    assert!(
        RowSpec::deserialize(TestVal::Map(vec![
            ("style".to_string(), TestVal::Str("bold".to_string())),
            ("title".to_string(), TestVal::Str("Sec".to_string())),
            (
                "kind".to_string(),
                TestVal::Str("section_header".to_string())
            ),
        ]))
        .unwrap_err()
        .to_string()
        .contains("unknown field")
    );
    assert!(
        RowSpec::deserialize(TestVal::Map(vec![
            ("title".to_string(), TestVal::Str("G".to_string())),
            ("kind".to_string(), TestVal::Str("gutter".to_string())),
        ]))
        .unwrap_err()
        .to_string()
        .contains("unknown field")
    );
    for dup_kind_row in [
        TestVal::Map(vec![
            ("kind".to_string(), TestVal::Str("data".to_string())),
            ("id".to_string(), TestVal::Str("r1".to_string())),
            ("kind".to_string(), TestVal::Str("data".to_string())),
        ]),
        TestVal::Map(vec![
            ("id".to_string(), TestVal::Str("r1".to_string())),
            ("kind".to_string(), TestVal::Str("data".to_string())),
            ("kind".to_string(), TestVal::Str("data".to_string())),
        ]),
        TestVal::Map(vec![
            (
                "kind".to_string(),
                TestVal::Str("section_header".to_string()),
            ),
            ("title".to_string(), TestVal::Str("Sec".to_string())),
            (
                "kind".to_string(),
                TestVal::Str("section_header".to_string()),
            ),
        ]),
        TestVal::Map(vec![
            ("kind".to_string(), TestVal::Str("gutter".to_string())),
            ("kind".to_string(), TestVal::Str("gutter".to_string())),
        ]),
    ] {
        let err = RowSpec::deserialize(dup_kind_row).unwrap_err().to_string();
        assert!(
            err.contains("duplicate field `kind`"),
            "expected duplicate field `kind`, got: {err}"
        );
    }
    assert!(
        RowSpec::deserialize(TestVal::Map(vec![(
            "id".to_string(),
            TestVal::Str("r1".to_string())
        )]))
        .unwrap_err()
        .to_string()
        .contains("missing field `kind`")
    );

    // 5. `kind` requires a strict string tag (never externally-tagged dict syntax).
    for non_string_kind in [
        TestVal::Map(vec![
            (
                "kind".to_string(),
                TestVal::Map(vec![("data".to_string(), TestVal::Null)]),
            ),
            ("id".to_string(), TestVal::Str("r1".to_string())),
        ]),
        TestVal::Map(vec![
            (
                "kind".to_string(),
                TestVal::Map(vec![("data".to_string(), TestVal::U64(123))]),
            ),
            ("id".to_string(), TestVal::Str("r1".to_string())),
        ]),
        TestVal::Map(vec![(
            "kind".to_string(),
            TestVal::Map(vec![("gutter".to_string(), TestVal::Null)]),
        )]),
    ] {
        assert!(RowSpec::deserialize(non_string_kind).is_err());
    }
    assert!(
        RowSpec::deserialize(TestVal::Map(vec![(
            "kind".to_string(),
            TestVal::Str("bogus".to_string()),
        )]))
        .unwrap_err()
        .to_string()
        .contains("unknown variant `bogus`")
    );

    // 6. Buffered enum map deserialization rejects empty or multi-key maps when `kind` is not first.
    for bad_enum_map in [
        TestVal::Map(vec![
            ("total".to_string(), TestVal::Null),
            ("extra".to_string(), TestVal::U64(1)),
        ]),
        TestVal::Map(vec![]),
    ] {
        let err = RowSpec::deserialize(TestVal::Map(vec![
            ("id".to_string(), TestVal::Str("r1".to_string())),
            ("style".to_string(), bad_enum_map),
            ("kind".to_string(), TestVal::Str("data".to_string())),
        ]))
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("map with a single key"),
            "expected single-key map error, got: {err}"
        );
    }

    // 7. Buffered row fields reject byte payloads regardless of `kind` position.
    for byte_row in [
        TestVal::Map(vec![
            ("kind".to_string(), TestVal::Str("data".to_string())),
            ("id".to_string(), TestVal::Bytes(b"r1".to_vec())),
        ]),
        TestVal::Map(vec![
            ("id".to_string(), TestVal::Bytes(b"r1".to_vec())),
            ("kind".to_string(), TestVal::Str("data".to_string())),
        ]),
    ] {
        assert!(RowSpec::deserialize(byte_row).is_err());
    }

    // 8. Integer-keyed enum maps and integer-keyed detailed cell maps are rejected
    // regardless of `kind` position (never selecting enum variants or struct fields by index).
    for (field, int_key) in [("style", 3u64), ("format", 0u64), ("currency", 1u64)] {
        let int_enum_map = TestVal::AnyMap(vec![(TestVal::U64(int_key), TestVal::Null)]);
        for row_val in [
            TestVal::Map(vec![
                ("kind".to_string(), TestVal::Str("data".to_string())),
                ("id".to_string(), TestVal::Str("r1".to_string())),
                (field.to_string(), int_enum_map.clone()),
            ]),
            TestVal::Map(vec![
                ("id".to_string(), TestVal::Str("r1".to_string())),
                (field.to_string(), int_enum_map),
                ("kind".to_string(), TestVal::Str("data".to_string())),
            ]),
        ] {
            assert!(
                RowSpec::deserialize(row_val).is_err(),
                "expected integer-keyed enum map for '{field}' to fail"
            );
        }
    }
    let int_detailed_cell = TestVal::AnyMap(vec![(TestVal::U64(0), TestVal::U64(10))]);
    for row_val in [
        TestVal::Map(vec![
            ("kind".to_string(), TestVal::Str("data".to_string())),
            ("id".to_string(), TestVal::Str("r1".to_string())),
            (
                "cells".to_string(),
                TestVal::Map(vec![("c1".to_string(), int_detailed_cell.clone())]),
            ),
        ]),
        TestVal::Map(vec![
            ("id".to_string(), TestVal::Str("r1".to_string())),
            (
                "cells".to_string(),
                TestVal::Map(vec![("c1".to_string(), int_detailed_cell)]),
            ),
            ("kind".to_string(), TestVal::Str("data".to_string())),
        ]),
    ] {
        assert!(RowSpec::deserialize(row_val).is_err());
    }
}

#[test]
fn test_sheet_name_rejects_control_quotes_and_future_function_call_tokens() {
    use f8_core::compiler::{Compiler, CompilerError, ErrorDiagnostic};

    let make_table = || {
        let mut t = TableSpec::new("T1", "Table 1");
        t.columns.push(ColumnSpec::new("c1"));
        t.rows.push(RowSpec::new("r1").with_cell("c1", 1.0));
        t
    };

    let invalid_names = [
        "Model\0A",
        "Model\x01A",
        "Model\nA",
        "Model\rA",
        "Model\tA",
        "Model\x7FA",
        "Model\u{0085}A",
        "10\" Pipe",
        "Tax BASE(2024)",
        "Scenario FILTER(A)",
        "Sheet STDEV.S(1)",
        "aBASE(1)",
        "foo_SORT(1)",
        ".FILTER(A)",
        "a.XLOOKUP(1)",
        "RésuméBASE(1)",
        "Tax PY(1)",
    ];

    for bad_name in invalid_names {
        let manifest = ProjectManifest {
            model_name: "SheetNameHardening".to_string(),
            theme: Default::default(),
            sheets: vec![SheetSpec {
                name: bad_name.to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("T1")]),
            }],
        };

        let val_err = manifest.validate().unwrap_err();
        assert!(
            matches!(val_err, ModelError::InvalidSheetName { ref sheet, .. } if sheet == bad_name),
            "expected validate() InvalidSheetName for {bad_name:?}, got {val_err:?}"
        );

        let compile_err = Compiler::compile(&manifest, &[make_table()]).unwrap_err();
        assert!(
            matches!(
                compile_err,
                CompilerError::Model(ModelError::InvalidSheetName { ref sheet, .. })
                    if sheet == bad_name
            ),
            "expected Compiler::compile() InvalidSheetName for {bad_name:?}, got {compile_err:?}"
        );
        assert!(
            matches!(
                compile_err.diagnostic(),
                ErrorDiagnostic::SpecificationError { table: None, .. }
            ),
            "expected SpecificationError(table: None) for {bad_name:?}"
        );
    }

    // Valid parenthesized, mixed-case, and non-calling names pass Pass 1 validation
    let valid_names = [
        "Summary (Base)",
        "Summary (BASE)",
        "Summary (PY)",
        "Tax Base(2024)",
        "2024BASE(1)",
        "A.BASE(1)",
        "O'Brien (PY)",
        "My _xlfn. Sheet",
    ];
    for good_name in valid_names {
        let manifest = ProjectManifest {
            model_name: "ValidSheetNames".to_string(),
            theme: Default::default(),
            sheets: vec![SheetSpec {
                name: good_name.to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("T1")]),
            }],
        };
        manifest
            .validate()
            .unwrap_or_else(|e| panic!("expected valid sheet name {good_name:?}, got {e:?}"));
        Compiler::compile(&manifest, &[make_table()])
            .unwrap_or_else(|e| panic!("expected compile ok for {good_name:?}, got {e:?}"));
    }
}

#[test]
fn test_multi_lane_collapsible_rejected_across_all_pass1_entrypoints() {
    use f8_core::compiler::ir::{self, IrError};
    use f8_core::compiler::layout::{LayoutError, LayoutPlanner};
    use f8_core::compiler::{Compiler, CompilerError, ErrorDiagnostic};
    use f8_core::model::Theme;

    let make_table = |id: &str, title: &str, collapsible: bool| {
        let mut t = TableSpec::new(id, title).with_collapsible(collapsible);
        t.columns.push(ColumnSpec::new("c1"));
        t.rows.push(RowSpec::new("r1").with_cell("c1", 1.0));
        t
    };

    // 1. 2-lane band where lane 1 has a 1-row untitled collapsible table fails across all 4 entrypoints
    let tables_2lane = vec![
        make_table("T_left", "Left", false),
        make_table("T_right", "", true), // 1-row untitled table, still rejected
        make_table("T_later", "Later", true),
    ];
    let manifest_2lane = ProjectManifest {
        model_name: "MultiLaneCollapsible".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "Dashboard".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: false,
            layout: Default::default(),
            print: None,
            bands: vec![
                BandSpec::new([LaneSpec::new(["T_left"]), LaneSpec::new(["T_right"])]),
                BandSpec::new([LaneSpec::new(["T_later"])]),
            ],
        }],
    };

    // Entrypoint 1: manifest.validate_with_tables
    let err_manifest = manifest_2lane
        .validate_with_tables(&tables_2lane)
        .unwrap_err();
    assert!(matches!(
        err_manifest,
        ModelError::CollapsibleTableInMultiLaneBand {
            ref sheet,
            band_index: 0,
            lane_index: 1,
            ref table,
        } if sheet == "Dashboard" && table.as_str() == "T_right"
    ));

    // Entrypoint 2: Compiler::compile (and SpecificationError { table: Some(...) })
    let err_compile = Compiler::compile(&manifest_2lane, &tables_2lane).unwrap_err();
    assert!(matches!(
        err_compile,
        CompilerError::Model(ModelError::CollapsibleTableInMultiLaneBand {
            ref sheet,
            band_index: 0,
            lane_index: 1,
            ref table,
        }) if sheet == "Dashboard" && table.as_str() == "T_right"
    ));
    assert!(matches!(
        err_compile.diagnostic(),
        ErrorDiagnostic::SpecificationError { table: Some(ref t), .. } if t == "T_right"
    ));

    // Entrypoint 3: ir::expand_workbook
    let err_expand = ir::expand_workbook(&manifest_2lane, &tables_2lane).unwrap_err();
    assert!(matches!(
        err_expand,
        IrError::Model(ModelError::CollapsibleTableInMultiLaneBand {
            ref sheet,
            band_index: 0,
            lane_index: 1,
            ref table,
        }) if sheet == "Dashboard" && table.as_str() == "T_right"
    ));

    // Entrypoint 4: LayoutPlanner::plan
    let empty_grid = ir::CellGrid::new();
    let theme = Theme::corporate_navy();
    let err_layout =
        LayoutPlanner::plan(&manifest_2lane, &tables_2lane, &empty_grid, &theme, None).unwrap_err();
    assert!(matches!(
        err_layout,
        LayoutError::Model(ModelError::CollapsibleTableInMultiLaneBand {
            ref sheet,
            band_index: 0,
            lane_index: 1,
            ref table,
        }) if sheet == "Dashboard" && table.as_str() == "T_right"
    ));

    // 2. Canonical ordering: multiple offending lanes/bands report the first offending coordinate
    let tables_multi_offend = vec![
        make_table("A1", "A1", false),
        make_table("B1", "B1", true),
        make_table("C1", "C1", true),
        make_table("D1", "D1", true),
    ];
    let manifest_multi_offend = ProjectManifest {
        model_name: "CanonicalOrder".to_string(),
        theme: Default::default(),
        sheets: vec![
            SheetSpec {
                name: "S1".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: false,
                layout: Default::default(),
                print: None,
                bands: vec![BandSpec::new([
                    LaneSpec::new(["A1"]),
                    LaneSpec::new(["B1", "C1"]),
                ])],
            },
            SheetSpec {
                name: "S2".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: false,
                layout: Default::default(),
                print: None,
                bands: vec![BandSpec::new([
                    LaneSpec::new(["D1"]),
                    LaneSpec::new(["E1"]),
                ])],
            },
        ],
    };
    let err_canon = manifest_multi_offend
        .validate_with_tables(&tables_multi_offend)
        .unwrap_err();
    assert!(matches!(
        err_canon,
        ModelError::CollapsibleTableInMultiLaneBand {
            ref sheet,
            band_index: 0,
            lane_index: 1,
            ref table,
        } if sheet == "S1" && table.as_str() == "B1"
    ));

    // 3. 8-lane band with collapsible tables fails in Pass 1 (before MaxGroupLevelExceeded in Pass 6b)
    let tables_8lane: Vec<TableSpec> = (0..8)
        .map(|i| make_table(&format!("L{i}"), &format!("Lane {i}"), true))
        .collect();
    let manifest_8lane = ProjectManifest {
        model_name: "EightLanes".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "Wide".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: false,
            layout: Default::default(),
            print: None,
            bands: vec![BandSpec::new(
                (0..8).map(|i| LaneSpec::new([format!("L{i}")])),
            )],
        }],
    };
    let err_8 = Compiler::compile(&manifest_8lane, &tables_8lane).unwrap_err();
    assert!(matches!(
        err_8,
        CompilerError::Model(ModelError::CollapsibleTableInMultiLaneBand {
            ref sheet,
            band_index: 0,
            lane_index: 0,
            ref table,
        }) if sheet == "Wide" && table.as_str() == "L0"
    ));

    // 4. Unknown table IDs are ignored by validate_with_tables so Pass 2/5 UnknownTable remains intact
    let manifest_unknown = ProjectManifest {
        model_name: "UnknownPreserved".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "S1".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: false,
            layout: Default::default(),
            print: None,
            bands: vec![BandSpec::new([
                LaneSpec::new(["Known"]),
                LaneSpec::new(["Missing"]),
            ])],
        }],
    };
    let known_table = make_table("Known", "Known", false);
    assert!(
        manifest_unknown
            .validate_with_tables(std::slice::from_ref(&known_table))
            .is_ok()
    );
    assert!(matches!(
        ir::expand_workbook(&manifest_unknown, std::slice::from_ref(&known_table)).unwrap_err(),
        IrError::UnknownTable { ref table, .. } if table.as_str() == "Missing"
    ));

    // 5. Duplicate TableIds do not mask a collapsible: true entry on direct validate_with_tables call
    let dup_tables = vec![
        make_table("Dup", "Dup", false),
        make_table("Dup", "Dup", true),
        make_table("Other", "Other", false),
    ];
    let manifest_dup = ProjectManifest {
        model_name: "DupNonMask".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "S1".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: false,
            layout: Default::default(),
            print: None,
            bands: vec![BandSpec::new([
                LaneSpec::new(["Dup"]),
                LaneSpec::new(["Other"]),
            ])],
        }],
    };
    assert!(matches!(
        manifest_dup.validate_with_tables(&dup_tables).unwrap_err(),
        ModelError::CollapsibleTableInMultiLaneBand { ref table, .. } if table.as_str() == "Dup"
    ));

    // 6. Single-lane bands (1 table or vertically stacked tables) allow collapsible: true
    let tables_single_lane = vec![
        make_table("Top", "Top Table", true),
        make_table("Bottom", "Bottom Table", true),
    ];
    let manifest_single_lane = ProjectManifest {
        model_name: "SingleLaneCollapsible".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "Model".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: false,
            layout: Default::default(),
            print: None,
            bands: vec![BandSpec::new([LaneSpec::new(["Top", "Bottom"])])],
        }],
    };
    assert!(
        manifest_single_lane
            .validate_with_tables(&tables_single_lane)
            .is_ok()
    );
    assert!(Compiler::compile(&manifest_single_lane, &tables_single_lane).is_ok());
}

#[test]
fn test_print_header_footer_page_arithmetic_guard_and_utf16_limit() {
    use f8_core::model::{
        HeaderFooterSection, HeaderFooterSpec, MAX_EXCEL_HEADER_FOOTER_UTF16, Theme,
        compile_header_footer, validate_header_footer_spec,
    };

    let theme = Theme::corporate_navy();
    let prefix = r#"&L&8&K525252&"Aptos,Regular""#;

    let compile_left = |template: &str, model_name: &str| {
        let spec = HeaderFooterSpec {
            left: Some(template.to_string()),
            center: None,
            right: None,
        };
        validate_header_footer_spec("S1", HeaderFooterSection::Footer, &spec, model_name).unwrap();
        compile_header_footer("S1", HeaderFooterSection::Footer, &spec, model_name, &theme).unwrap()
    };

    // 1. Guarded {page} tokens followed by [whitespace]*[+-][whitespace]*[0-9] splice &8 after &P
    for (template, model_name, expected_body) in [
        ("Page {page}-2025", "Acme", "Page &P&8-2025"),
        ("Page {page}+1", "Acme", "Page &P&8+1"),
        ("Page {page} - 2025", "Acme", "Page &P&8 - 2025"),
        ("Page {page}+ 5", "Acme", "Page &P&8+ 5"),
        ("{page}{model}", "-2025", "&P&8-2025"),
        ("{page}{model}", "+1", "&P&8+1"),
        ("{page}+{model}", "2025", "&P&8+2025"),
        ("{page}-1 / {page}+2", "Acme", "&P&8-1 / &P&8+2"),
    ] {
        assert_eq!(
            compile_left(template, model_name),
            format!("{prefix}{expected_body}"),
            "guarded mismatch for template={template:?}, model={model_name:?}"
        );
    }

    // 2. Unguarded templates remain untouched (never corrupting literal &P, trailing {page}, adjacent digits, or text)
    for (template, model_name, expected_body) in [
        ("A&P-2025", "Acme", "A&&P-2025"),
        ("Page {page}", "Acme", "Page &P"),
        ("{page}2025", "Acme", "&P2025"),
        ("Page {page}-Forecast", "Acme", "Page &P-Forecast"),
        (
            "Page {page} of {pages} ({date})",
            "Acme",
            "Page &P of &N (&D)",
        ),
    ] {
        assert_eq!(
            compile_left(template, model_name),
            format!("{prefix}{expected_body}"),
            "unguarded mismatch for template={template:?}, model={model_name:?}"
        );
    }

    // 3. 255 / 256 UTF-16 boundary includes spliced &8 guard (+2 UTF-16 code units)
    let prefix_u16 = prefix.encode_utf16().count();
    // "{page}-1" expands to "&P&8-1" (6 UTF-16 units)
    let exact_guarded = format!(
        "{}{{page}}-1",
        "A".repeat(MAX_EXCEL_HEADER_FOOTER_UTF16 - prefix_u16 - 6)
    );
    let ok = compile_left(&exact_guarded, "Acme");
    assert_eq!(ok.encode_utf16().count(), MAX_EXCEL_HEADER_FOOTER_UTF16);
    assert!(ok.ends_with("&P&8-1"));

    let over_guarded = format!(
        "{}{{page}}-1",
        "A".repeat(MAX_EXCEL_HEADER_FOOTER_UTF16 - prefix_u16 - 5)
    );
    let over_spec = HeaderFooterSpec {
        left: Some(over_guarded),
        center: None,
        right: None,
    };
    let err = compile_header_footer(
        "S1",
        HeaderFooterSection::Footer,
        &over_spec,
        "Acme",
        &theme,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ModelError::PrintHeaderFooterTooLong {
            utf16_len: 256,
            max: 255,
            ..
        }
    ));

    // Same padding with non-arithmetic "{page}-A" expands to "&P-A" (4 UTF-16 units) -> 254 <= 255 -> Ok
    let non_arith_same_pad = format!(
        "{}{{page}}-A",
        "A".repeat(MAX_EXCEL_HEADER_FOOTER_UTF16 - prefix_u16 - 5)
    );
    let ok_non_arith = compile_left(&non_arith_same_pad, "Acme");
    assert_eq!(ok_non_arith.encode_utf16().count(), 254);
    assert!(ok_non_arith.ends_with("&P-A"));
}

#[test]
fn test_column_spec_max_header_chars_measures_widest_line() {
    let lf = ColumnSpec::new("lf").with_header("Revenue\n($M)");
    assert_eq!(lf.max_header_chars(), 7);

    let crlf = ColumnSpec::new("crlf").with_header("Revenue\r\n($ in millions)");
    assert_eq!(crlf.max_header_chars(), 15);

    let cr = ColumnSpec::new("cr").with_header("Line 1\rLine 22");
    assert_eq!(cr.max_header_chars(), 7);

    let cjk = ColumnSpec::new("cjk").with_header("売上高\r\n(百万円)");
    assert_eq!(cjk.max_header_chars(), 8);
}
