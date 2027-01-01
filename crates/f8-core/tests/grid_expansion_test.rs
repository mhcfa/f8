#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use f8_core::compiler::ir::{
    CellId, CellPayload, IrError, SymbolTable, expand_grid, expand_table, expand_workbook,
};
use f8_core::expr::ast::Expr;
use f8_core::model::format::{CurrencyCode, FormatPreset, SemanticStyle};
use f8_core::model::id::{ColId, RowId, SheetId, TableId};
use f8_core::model::manifest::{ProjectManifest, SheetSpec};
use f8_core::model::table::{
    CellInput, ColumnSpec, DetailedCellInput, RowSpec, TableSpec, ValueLiteral,
};
use indexmap::IndexMap;

fn create_simple_table(table_id: &str, cols: &[&str], rows: Vec<RowSpec>) -> TableSpec {
    TableSpec {
        id: TableId::from(table_id),
        title: format!("Title for {table_id}"),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: cols.iter().map(|&c| ColumnSpec::new(c)).collect(),
        rows,
        conditional_formats: Vec::new(),
    }
}

#[test]
fn test_scenario_1_expand_literal_row_across_columns() {
    let mut cells = IndexMap::new();
    cells.insert("2021A".into(), CellInput::number(100.0));
    cells.insert("2022A".into(), CellInput::number(110.0));
    cells.insert("2023A".into(), CellInput::number(120.0));

    let row = RowSpec::new("revenue").with_cells(cells);

    let table = create_simple_table("IncomeStatement", &["2021A", "2022A", "2023A"], vec![row]);

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .expect("registration succeeds");

    let cells = expand_table(&symbols, &table).expect("expansion succeeds");
    assert_eq!(cells.len(), 3);

    assert_eq!(
        cells[0].id,
        CellId::new("IncomeStatement", "revenue", "2021A")
    );
    assert_eq!(
        cells[0].payload,
        CellPayload::Literal(ValueLiteral::Number(100.0))
    );
    assert_eq!(cells[0].sheet, SheetId::from("Model"));

    assert_eq!(
        cells[1].id,
        CellId::new("IncomeStatement", "revenue", "2022A")
    );
    assert_eq!(
        cells[1].payload,
        CellPayload::Literal(ValueLiteral::Number(110.0))
    );

    assert_eq!(
        cells[2].id,
        CellId::new("IncomeStatement", "revenue", "2023A")
    );
    assert_eq!(
        cells[2].payload,
        CellPayload::Literal(ValueLiteral::Number(120.0))
    );
}

#[test]
fn test_scenario_2_expand_uniform_formula_row_across_columns() {
    let row = RowSpec::new("ebit")
        .with_format(Some(FormatPreset::Currency))
        .with_expr("IncomeStatement[\"revenue\", @col] * 0.1");

    let table = create_simple_table("IncomeStatement", &["2024E", "2025E"], vec![row]);

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .expect("registration succeeds");

    let cells = expand_table(&symbols, &table).expect("expansion succeeds");
    assert_eq!(cells.len(), 2);

    let expected_ast =
        Expr::parse("IncomeStatement[\"revenue\", @col] * 0.1").expect("valid formula");

    assert_eq!(cells[0].id, CellId::new("IncomeStatement", "ebit", "2024E"));
    assert_eq!(cells[0].payload, CellPayload::Formula(expected_ast.clone()));
    assert_eq!(cells[0].format, Some(FormatPreset::Currency));
    assert_eq!(cells[0].note, None);

    assert_eq!(cells[1].id, CellId::new("IncomeStatement", "ebit", "2025E"));
    assert_eq!(cells[1].payload, CellPayload::Formula(expected_ast));
    assert_eq!(cells[1].format, Some(FormatPreset::Currency));
    assert_eq!(cells[1].note, None);
}

#[test]
fn test_scenario_3_expand_vector_row_with_point_overrides() {
    let mut cells = IndexMap::new();
    cells.insert(
        "2023A".into(),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(100.0)),
            note: Some("Actual 10-K".to_string()),
            ..Default::default()
        }),
    );

    let row = RowSpec::new("revenue")
        .with_format(Some(FormatPreset::Currency))
        .with_expr("IncomeStatement[\"revenue\", col.prev] * 1.05")
        .with_cells(cells);

    let table = create_simple_table("IncomeStatement", &["2023A", "2024E", "2025E"], vec![row]);

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .expect("registration succeeds");

    let cells = expand_table(&symbols, &table).expect("expansion succeeds");
    assert_eq!(cells.len(), 3);

    // 2023A: Cell Override Literal
    assert_eq!(
        cells[0].id,
        CellId::new("IncomeStatement", "revenue", "2023A")
    );
    assert_eq!(
        cells[0].payload,
        CellPayload::Literal(ValueLiteral::Number(100.0))
    );
    assert_eq!(cells[0].note.as_deref(), Some("Actual 10-K"));

    // 2024E: Vector Formula
    assert_eq!(
        cells[1].id,
        CellId::new("IncomeStatement", "revenue", "2024E")
    );
    assert!(cells[1].payload.is_formula());
    assert_eq!(cells[1].note, None);

    // 2025E: Vector Formula
    assert_eq!(
        cells[2].id,
        CellId::new("IncomeStatement", "revenue", "2025E")
    );
    assert!(cells[2].payload.is_formula());
    assert_eq!(cells[2].note, None);
}

#[test]
fn test_scenario_4_metadata_and_format_preset_propagation() {
    let mut cells = IndexMap::new();
    cells.insert("2023A".into(), CellInput::number(100.0));
    cells.insert("2024E".into(), CellInput::number(105.0));
    cells.insert(
        "2025E".into(),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(110.0)),
            note: Some("Forecast update".to_string()),
            currency: None,
            ..Default::default()
        }),
    );

    let row = RowSpec::new("revenue")
        .with_format(Some(FormatPreset::Currency))
        .with_cells(cells);

    let table = create_simple_table("IncomeStatement", &["2023A", "2024E", "2025E"], vec![row]);

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .expect("registration succeeds");

    let cells = expand_table(&symbols, &table).expect("expansion succeeds");
    assert_eq!(cells.len(), 3);

    // 2023A: Inherits format, zero note
    assert_eq!(cells[0].format, Some(FormatPreset::Currency));
    assert_eq!(cells[0].note, None);

    // 2024E: Inherits format, zero note
    assert_eq!(cells[1].format, Some(FormatPreset::Currency));
    assert_eq!(cells[1].note, None);

    // 2025E: Inherits format, explicit cell note
    assert_eq!(cells[2].format, Some(FormatPreset::Currency));
    assert_eq!(cells[2].note.as_deref(), Some("Forecast update"));
}

#[test]
fn test_scenario_5_actionable_formula_parse_error_diagnostic() {
    let row = RowSpec::new("bad_calc").with_expr("IncomeStatement[\"revenue\", @col] + * 5");

    let table = create_simple_table("IncomeStatement", &["2024E"], vec![row]);

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .expect("registration succeeds");

    let err = expand_table(&symbols, &table).unwrap_err();
    let IrError::FormulaParse { table, row, .. } = err else {
        panic!("expected IrError::FormulaParse, got {err:?}");
    };
    assert_eq!(table, TableId::from("IncomeStatement"));
    assert_eq!(row, Some(RowId::from("bad_calc")));
}

#[test]
fn test_scenario_6_end_to_end_workbook_orchestration() {
    let manifest = ProjectManifest {
        model_name: "LBO_Model".to_string(),
        theme: Default::default(),
        sheets: vec![
            SheetSpec {
                name: "Summary".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("Assumptions")]),
            },
            SheetSpec {
                name: "Model".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("IncomeStatement")]),
            },
        ],
    };

    let mut assumptions_cells = IndexMap::new();
    assumptions_cells.insert("value".into(), CellInput::number(0.21));
    let assumptions_table = create_simple_table(
        "Assumptions",
        &["value"],
        vec![
            RowSpec::new("tax_rate")
                .with_format(Some(FormatPreset::Percentage))
                .with_cells(assumptions_cells),
        ],
    );

    let mut is_cells = IndexMap::new();
    is_cells.insert("2023A".into(), CellInput::number(1000.0));
    is_cells.insert("2024E".into(), CellInput::number(1100.0));
    let is_table = create_simple_table(
        "IncomeStatement",
        &["2023A", "2024E"],
        vec![
            RowSpec::new("revenue")
                .with_format(Some(FormatPreset::Currency))
                .with_cells(is_cells),
        ],
    );

    let (symbols, grid) = expand_workbook(&manifest, &[assumptions_table, is_table])
        .expect("workbook expansion succeeds");

    assert_eq!(symbols.sheet_ids().count(), 2);
    assert_eq!(symbols.tables_on_sheet(&SheetId::from("Summary")).len(), 1);
    assert_eq!(symbols.tables_on_sheet(&SheetId::from("Model")).len(), 1);

    assert_eq!(grid.len(), 3);
    assert!(grid.contains(&CellId::new("Assumptions", "tax_rate", "value")));
    assert!(grid.contains(&CellId::new("IncomeStatement", "revenue", "2023A")));
    assert!(grid.contains(&CellId::new("IncomeStatement", "revenue", "2024E")));

    // Verify sheet assignment on CellNodes
    let tax_node = grid
        .get(&CellId::new("Assumptions", "tax_rate", "value"))
        .unwrap();
    assert_eq!(tax_node.sheet, SheetId::from("Summary"));

    let is_node = grid
        .get(&CellId::new("IncomeStatement", "revenue", "2023A"))
        .unwrap();
    assert_eq!(is_node.sheet, SheetId::from("Model"));
}

#[test]
fn test_scenario_7_reject_table_not_in_symbol_table() {
    let mut cells = IndexMap::new();
    cells.insert("2024E".into(), CellInput::number(100.0));
    let table = create_simple_table(
        "UnknownTable",
        &["2024E"],
        vec![RowSpec::new("revenue").with_cells(cells)],
    );
    let symbols = SymbolTable::new();

    let err = expand_table(&symbols, &table).unwrap_err();
    let IrError::UnknownTable { table, context } = err else {
        panic!("expected IrError::UnknownTable, got {err:?}");
    };
    assert_eq!(table, TableId::from("UnknownTable"));
    assert_eq!(context, "grid expansion");
}

#[test]
fn test_expand_multi_tier_column_with_vector_rules() {
    let mut table = TableSpec {
        id: TableId::from("BalanceSheet"),
        title: "Balance Sheet".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![
            ColumnSpec::new("2021A").with_headers(["Historical", "2021A"]),
            ColumnSpec::new("2022A").with_headers(["Historical", "2022A"]),
            ColumnSpec::new("2023A").with_headers(["Historical", "2023A"]),
            ColumnSpec::new("2024E").with_headers(["Forecast", "2024E"]),
            ColumnSpec::new("2025E").with_headers(["Forecast", "2025E"]),
        ],
        rows: vec![],
        conditional_formats: Vec::new(),
    };

    let mut cells = IndexMap::new();
    cells.insert("2021A".into(), CellInput::number(50.0));
    cells.insert("2022A".into(), CellInput::number(60.0));
    cells.insert("2023A".into(), CellInput::number(70.0));

    table.rows = vec![
        RowSpec::new("cash")
            .with_format(Some(FormatPreset::Currency))
            .with_expr("BalanceSheet[\"cash\", col.prev] + 10.0")
            .with_cells(cells),
    ];

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .expect("registration succeeds");

    let cells = expand_table(&symbols, &table).expect("expansion succeeds");
    assert_eq!(cells.len(), 5);

    // Columns are in exact order: 2021A, 2022A, 2023A, 2024E, 2025E
    assert_eq!(cells[0].id.col, ColId::from("2021A"));
    assert_eq!(
        cells[0].payload,
        CellPayload::Literal(ValueLiteral::Number(50.0))
    );
    assert_eq!(cells[1].id.col, ColId::from("2022A"));
    assert_eq!(cells[2].id.col, ColId::from("2023A"));
    assert_eq!(cells[3].id.col, ColId::from("2024E"));
    assert!(cells[3].payload.is_formula());
    assert_eq!(cells[4].id.col, ColId::from("2025E"));
    assert!(cells[4].payload.is_formula());
}

#[test]
fn test_expand_workbook_unassigned_table_rejected() {
    let manifest = ProjectManifest {
        model_name: "Test".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "Summary".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: true,
            layout: Default::default(),
            print: None,
            bands: SheetSpec::stacked_bands([TableId::from("Assumptions")]),
        }],
    };

    let mut t1_cells = IndexMap::new();
    t1_cells.insert("value".into(), CellInput::number(0.21));
    let table1 = create_simple_table(
        "Assumptions",
        &["value"],
        vec![RowSpec::new("tax_rate").with_cells(t1_cells)],
    );

    let mut t2_cells = IndexMap::new();
    t2_cells.insert("value".into(), CellInput::number(1.0));
    let table2 = create_simple_table(
        "OrphanTable",
        &["value"],
        vec![RowSpec::new("foo").with_cells(t2_cells)],
    );

    let err = expand_workbook(&manifest, &[table1, table2]).unwrap_err();
    let IrError::UnknownTable { table, context } = err else {
        panic!("expected IrError::UnknownTable, got {err:?}");
    };
    assert_eq!(table, TableId::from("OrphanTable"));
    assert!(context.contains("unassigned table"));
}

#[test]
fn test_expand_grid_multi_table() {
    let mut t1_cells = IndexMap::new();
    t1_cells.insert("c1".into(), CellInput::number(1.0));
    t1_cells.insert("c2".into(), CellInput::number(2.0));
    let t1 = create_simple_table(
        "TableA",
        &["c1", "c2"],
        vec![RowSpec::new("r1").with_cells(t1_cells)],
    );

    let mut t2_cells = IndexMap::new();
    t2_cells.insert("c1".into(), CellInput::number(3.0));
    let t2 = create_simple_table(
        "TableB",
        &["c1"],
        vec![RowSpec::new("r2").with_cells(t2_cells)],
    );

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Sheet1"), &t1)
        .unwrap();
    symbols
        .register_table(SheetId::from("Sheet1"), &t2)
        .unwrap();

    let grid = expand_grid(&symbols, &[t1, t2]).unwrap();
    assert_eq!(grid.len(), 3);
    assert_eq!(
        grid.get(&CellId::new("TableA", "r1", "c1"))
            .unwrap()
            .payload,
        CellPayload::Literal(ValueLiteral::Number(1.0))
    );
    assert_eq!(
        grid.get(&CellId::new("TableA", "r1", "c2"))
            .unwrap()
            .payload,
        CellPayload::Literal(ValueLiteral::Number(2.0))
    );
    assert_eq!(
        grid.get(&CellId::new("TableB", "r2", "c1"))
            .unwrap()
            .payload,
        CellPayload::Literal(ValueLiteral::Number(3.0))
    );
}

#[test]
fn test_expand_column_vector_formula_broadcasts_downward() {
    let actual_col = ColumnSpec::new("actual").with_format(Some(FormatPreset::Currency));
    let forecast_col = ColumnSpec::new("forecast")
        .with_format(Some(FormatPreset::Currency))
        .with_expr("IncomeStatement[\"revenue\", \"actual\"] * 1.1");

    let mut rev_cells = IndexMap::new();
    rev_cells.insert("actual".into(), CellInput::number(100.0));

    let mut cogs_cells = IndexMap::new();
    cogs_cells.insert("actual".into(), CellInput::number(50.0));

    let mut opex_cells = IndexMap::new();
    opex_cells.insert("actual".into(), CellInput::number(30.0));
    // 0D Point override on forecast
    opex_cells.insert("forecast".into(), CellInput::number(35.0));

    let table = TableSpec {
        id: TableId::from("IncomeStatement"),
        title: "Income Statement".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![actual_col, forecast_col],
        rows: vec![
            RowSpec::new("revenue").with_cells(rev_cells),
            RowSpec::new("cogs").with_cells(cogs_cells),
            RowSpec::new("opex").with_cells(opex_cells),
        ],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 6);

    // Revenue: actual is literal, forecast is formula from column rule
    assert_eq!(
        cells[0].id,
        CellId::new("IncomeStatement", "revenue", "actual")
    );
    assert_eq!(
        cells[0].payload,
        CellPayload::Literal(ValueLiteral::Number(100.0))
    );
    assert_eq!(
        cells[1].id,
        CellId::new("IncomeStatement", "revenue", "forecast")
    );
    assert!(cells[1].payload.is_formula());

    // COGS: actual is literal, forecast is formula from column rule
    assert_eq!(
        cells[2].id,
        CellId::new("IncomeStatement", "cogs", "actual")
    );
    assert_eq!(
        cells[3].id,
        CellId::new("IncomeStatement", "cogs", "forecast")
    );
    assert!(cells[3].payload.is_formula());

    // Opex: actual is literal, forecast is point literal override
    assert_eq!(
        cells[4].id,
        CellId::new("IncomeStatement", "opex", "actual")
    );
    assert_eq!(
        cells[4].payload,
        CellPayload::Literal(ValueLiteral::Number(30.0))
    );
    assert_eq!(
        cells[5].id,
        CellId::new("IncomeStatement", "opex", "forecast")
    );
    assert_eq!(
        cells[5].payload,
        CellPayload::Literal(ValueLiteral::Number(35.0))
    );
}

#[test]
fn test_descriptor_column_isolates_formulas_and_enforces_assignment() {
    let desc_col = ColumnSpec::descriptor("desc", "Description");
    let col1 = ColumnSpec::new("c1");

    // Unassigned descriptor column halts with UnassignedCell even if row has expr
    let unassigned_table = TableSpec {
        id: TableId::from("T_Unassigned"),
        title: "Test".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![desc_col.clone(), col1.clone()],
        rows: vec![RowSpec::new("r1").with_expr("100")],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &unassigned_table)
        .unwrap();

    let err = expand_table(&symbols, &unassigned_table).unwrap_err();
    assert!(matches!(
        err,
        IrError::UnassignedCell { table, row, column }
            if table.as_str() == "T_Unassigned" && row.as_str() == "r1" && column.as_str() == "desc"
    ));

    // Assigned descriptor column emits literal and isolates row formula
    let mut r1_cells = IndexMap::new();
    r1_cells.insert("desc".into(), CellInput::string("Revenue Label"));

    let assigned_table = TableSpec {
        id: TableId::from("T_Assigned"),
        title: "Test".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![desc_col, col1],
        rows: vec![RowSpec::new("r1").with_expr("100").with_cells(r1_cells)],
        conditional_formats: Vec::new(),
    };

    let mut symbols2 = SymbolTable::new();
    symbols2
        .register_table(SheetId::from("Model"), &assigned_table)
        .unwrap();

    let cells = expand_table(&symbols2, &assigned_table).unwrap();
    assert_eq!(cells.len(), 2);

    // Descriptor cell is string literal
    assert_eq!(
        cells[0].payload,
        CellPayload::Literal(ValueLiteral::String("Revenue Label".to_string()))
    );

    // Measure cell receives row formula broadcast
    assert!(cells[1].payload.is_formula());
}

#[test]
fn test_column_formula_parse_error_diagnostic() {
    let bad_col = ColumnSpec::new("bad_col").with_expr("1 + * 2");

    let table = TableSpec {
        id: TableId::from("BadColTable"),
        title: "Bad Col".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![bad_col],
        rows: vec![RowSpec::new("r1")],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let err = expand_table(&symbols, &table).unwrap_err();
    let IrError::FormulaParse {
        table, row, column, ..
    } = &err
    else {
        panic!("expected FormulaParse error, got {err:?}");
    };
    assert_eq!(table.as_str(), "BadColTable");
    assert_eq!(*row, None);
    assert_eq!(column.as_ref().map(|c| c.as_str()), Some("bad_col"));

    let err_msg = err.to_string();
    assert!(err_msg.contains("col 'bad_col'"));
    assert!(!err_msg.contains("row ''"));
}

#[test]
fn test_descriptor_column_format_isolation() {
    let desc_col = ColumnSpec::descriptor("d_col", "Desc Col");
    let mut row_cells = IndexMap::new();
    row_cells.insert("d_col".into(), CellInput::string("Label"));

    let row = RowSpec::new("r1")
        .with_format(Some(FormatPreset::Currency))
        .with_decimals(Some(2))
        .with_cells(row_cells);

    let table = TableSpec {
        id: TableId::from("DualDesc"),
        title: "Descriptor Isolation Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![desc_col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    // Descriptor column must NOT inherit row's Currency format or decimals
    assert_eq!(cells[0].format, None);
    assert_eq!(cells[0].decimals, None);
}

#[test]
fn test_scenario_1_symmetrical_2d_border_composition_at_matrix_intersection() {
    let col = ColumnSpec::new("fy").with_style(Some(SemanticStyle::Total));
    let row = RowSpec::new("net_income")
        .with_style(Some(SemanticStyle::Total))
        .with_expr("100");

    let table = TableSpec {
        id: TableId::from("IncomeStatement"),
        title: "Income Statement".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    let cell = &cells[0];
    assert_eq!(cell.horizontal, SemanticStyle::Total);
    assert_eq!(cell.vertical, SemanticStyle::Total);
    assert!(cell.is_bold());
}

#[test]
fn test_scenario_2_cell_reset_suppresses_inherited_summary_borders() {
    let col = ColumnSpec::descriptor("line_item", "Line Item");
    let mut row_cells = IndexMap::new();
    row_cells.insert(
        ColId::from("line_item"),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::String("Gross Profit".to_string())),
            expr: None,
            style: Some(SemanticStyle::Data),
            highlight: None,
            shade: None,
            format: None,
            decimals: None,
            note: None,
            currency: None,
            indent: None,
        }),
    );

    let row = RowSpec::new("gross_profit")
        .with_style(Some(SemanticStyle::Subtotal))
        .with_cells(row_cells);

    let table = TableSpec {
        id: TableId::from("IncomeStatement"),
        title: "Income Statement".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    let cell = &cells[0];
    // Explicit cell reset to Data suppresses both horizontal and vertical summary rules
    assert_eq!(cell.horizontal, SemanticStyle::Data);
    assert_eq!(cell.vertical, SemanticStyle::Data);
    assert!(!cell.is_bold());
}

#[test]
fn test_scenario_3_cell_precision_override_wins_over_vector_decimals() {
    let col = ColumnSpec::new("q1").with_decimals(Some(2));
    let mut row_cells = IndexMap::new();
    row_cells.insert(
        ColId::from("q1"),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(1.2345)),
            expr: None,
            style: None,
            highlight: None,
            shade: None,
            format: None,
            decimals: Some(4),
            note: None,
            currency: None,
            indent: None,
        }),
    );

    let row = RowSpec::new("eps")
        .with_decimals(Some(2))
        .with_cells(row_cells);

    let table = TableSpec {
        id: TableId::from("EPS"),
        title: "EPS Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].decimals, Some(4));
}

#[test]
fn test_scenario_4_measure_vector_precision_conflict_rejected() {
    let col = ColumnSpec::new("c1").with_decimals(Some(0));
    let row = RowSpec::new("r1").with_decimals(Some(2)).with_expr("100");

    let table = TableSpec {
        id: TableId::from("ConflictTable"),
        title: "Conflict Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let err = expand_table(&symbols, &table).unwrap_err();
    let IrError::DecimalsConflict {
        table,
        row,
        column,
        row_decimals,
        col_decimals,
    } = err
    else {
        panic!("expected DecimalsConflict, got {err:?}");
    };
    assert_eq!(table.as_str(), "ConflictTable");
    assert_eq!(row.as_str(), "r1");
    assert_eq!(column.as_str(), "c1");
    assert_eq!(row_decimals, 2);
    assert_eq!(col_decimals, 0);
}

#[test]
fn test_scenario_6_point_highlight_override_suppresses_vector_highlight() {
    let col = ColumnSpec::new("c1");
    let mut row_cells = IndexMap::new();
    row_cells.insert(
        ColId::from("c1"),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(50.0)),
            expr: None,
            style: None,
            highlight: Some(false),
            shade: None,
            format: None,
            decimals: None,
            note: None,
            currency: None,
            indent: None,
        }),
    );

    let row = RowSpec::new("r1")
        .with_highlight(Some(true))
        .with_cells(row_cells);

    let table = TableSpec {
        id: TableId::from("HighlightTable"),
        title: "Highlight Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    assert!(!cells[0].is_highlight);
}

#[test]
fn test_scenario_7_highlight_inheritance_from_row_or_column() {
    let col_highlight = ColumnSpec::new("c_hi").with_highlight(Some(true));
    let col_normal = ColumnSpec::new("c_norm");

    let row_hi = RowSpec::new("r_hi")
        .with_highlight(Some(true))
        .with_expr("1");
    let row_norm = RowSpec::new("r_norm").with_expr("2");

    let table = TableSpec {
        id: TableId::from("InheritanceTable"),
        title: "Inheritance Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![col_highlight, col_normal],
        rows: vec![row_hi, row_norm],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 4);

    // ("r_hi", "c_hi") -> row: true, col: true -> true
    assert!(cells[0].is_highlight);
    // ("r_hi", "c_norm") -> row: true, col: false -> true
    assert!(cells[1].is_highlight);
    // ("r_norm", "c_hi") -> row: false, col: true -> true
    assert!(cells[2].is_highlight);
    // ("r_norm", "c_norm") -> row: false, col: false -> false
    assert!(!cells[3].is_highlight);
}

#[test]
fn test_scenario_1_point_currency_override_wins_over_vectors_and_table() {
    let col = ColumnSpec::new("c1")
        .with_format(Some(FormatPreset::Currency))
        .with_currency(Some(CurrencyCode::Gbp));

    let mut row_cells = IndexMap::new();
    row_cells.insert(
        ColId::from("c1"),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(100.0)),
            currency: Some(CurrencyCode::Chf),
            ..Default::default()
        }),
    );

    let row = RowSpec::new("r1")
        .with_format(Some(FormatPreset::Currency))
        .with_currency(Some(CurrencyCode::Jpy))
        .with_cells(row_cells);

    let table = TableSpec {
        id: TableId::from("Tier1Table"),
        title: "Tier 1 Table".to_string(),
        subtitles: Vec::new(),
        currency: Some(CurrencyCode::Eur),
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].currency, Some(CurrencyCode::Chf));
}

#[test]
fn test_scenario_2_vector_currency_wins_over_table_default() {
    let col = ColumnSpec::new("c1")
        .with_format(Some(FormatPreset::Currency))
        .with_currency(Some(CurrencyCode::Gbp));

    let row = RowSpec::new("r1")
        .with_format(Some(FormatPreset::Currency))
        .with_expr("100");

    let table = TableSpec {
        id: TableId::from("Tier2Table"),
        title: "Tier 2 Table".to_string(),
        subtitles: Vec::new(),
        currency: Some(CurrencyCode::Eur),
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].currency, Some(CurrencyCode::Gbp));
}

#[test]
fn test_scenario_3_measure_vector_currency_conflict_rejected() {
    let col = ColumnSpec::new("c1")
        .with_format(Some(FormatPreset::Currency))
        .with_currency(Some(CurrencyCode::Usd));

    let row = RowSpec::new("r1")
        .with_format(Some(FormatPreset::Currency))
        .with_currency(Some(CurrencyCode::Eur))
        .with_expr("100");

    let table = TableSpec {
        id: TableId::from("ConflictTable"),
        title: "Conflict Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let err = expand_table(&symbols, &table).unwrap_err();
    assert!(matches!(
        err,
        IrError::CurrencyConflict {
            row_currency: CurrencyCode::Eur,
            col_currency: CurrencyCode::Usd,
            ..
        }
    ));
}

#[test]
fn test_scenario_4_harmonious_measure_vector_currencies_accepted() {
    let col = ColumnSpec::new("c1")
        .with_format(Some(FormatPreset::Currency))
        .with_currency(Some(CurrencyCode::Eur));

    let row = RowSpec::new("r1")
        .with_format(Some(FormatPreset::Currency))
        .with_currency(Some(CurrencyCode::Eur))
        .with_expr("100");

    let table = TableSpec {
        id: TableId::from("HarmoniousTable"),
        title: "Harmonious Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].currency, Some(CurrencyCode::Eur));
}

#[test]
fn test_scenario_5_table_default_applies_when_vectors_omit_currency() {
    let col = ColumnSpec::new("c1").with_format(Some(FormatPreset::Currency));

    let row = RowSpec::new("r1")
        .with_format(Some(FormatPreset::Currency))
        .with_expr("100");

    let table = TableSpec {
        id: TableId::from("TableDefault"),
        title: "Table Default".to_string(),
        subtitles: Vec::new(),
        currency: Some(CurrencyCode::Eur),
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].currency, Some(CurrencyCode::Eur));
}

#[test]
fn test_scenario_6_fallback_to_usd_when_omitted_across_all_tiers() {
    let col = ColumnSpec::new("c1").with_format(Some(FormatPreset::Currency));

    let row = RowSpec::new("r1")
        .with_format(Some(FormatPreset::Currency))
        .with_expr("100");

    let table = TableSpec {
        id: TableId::from("UsdFallback"),
        title: "USD Fallback Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![col],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].currency, Some(CurrencyCode::Usd));
}

#[test]
fn test_scenario_7_non_currency_format_presets_resolve_none() {
    let col_num = ColumnSpec::new("c_num").with_format(Some(FormatPreset::Number));
    let col_pct = ColumnSpec::new("c_pct").with_format(Some(FormatPreset::Percentage));
    let col_date = ColumnSpec::new("c_date").with_format(Some(FormatPreset::Date));
    let col_txt = ColumnSpec::new("c_txt").with_format(Some(FormatPreset::Text));

    let row = RowSpec::new("r1").with_expr("1");

    let table = TableSpec {
        id: TableId::from("NonCurrency"),
        title: "Non Currency Table".to_string(),
        subtitles: Vec::new(),
        currency: Some(CurrencyCode::Eur),
        collapsible: false,
        columns: vec![col_num, col_pct, col_date, col_txt],
        rows: vec![row],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 4);
    for cell in &cells {
        assert_eq!(cell.currency, None);
    }
}

#[test]
fn test_scenario_10_descriptor_axis_isolation_suppresses_currency_and_conflicts() {
    let table_desc_only = TableSpec {
        id: TableId::from("DescOnly"),
        title: "Descriptor Only Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![ColumnSpec::descriptor("desc", "Description")],
        rows: vec![
            RowSpec::new("r1")
                .with_format(Some(FormatPreset::Currency))
                .with_currency(Some(CurrencyCode::Eur))
                .with_cells({
                    let mut map = IndexMap::new();
                    map.insert(ColId::from("desc"), CellInput::string("Label"));
                    map
                }),
        ],
        conditional_formats: Vec::new(),
    };

    let mut symbols_desc = SymbolTable::new();
    symbols_desc
        .register_table(SheetId::from("Model"), &table_desc_only)
        .unwrap();

    let cells = expand_table(&symbols_desc, &table_desc_only).unwrap();
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].currency, None);
}

#[test]
fn test_scenario_11_cell_level_indentation_expansion_and_defaults() {
    let table = TableSpec {
        id: TableId::from("IndentedTable"),
        title: "Indented Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![
            ColumnSpec::descriptor("line_item", "Line Item"),
            ColumnSpec::new("val"),
        ],
        rows: vec![
            RowSpec::new("r1").with_cells({
                let mut map = IndexMap::new();
                map.insert(
                    ColId::from("line_item"),
                    CellInput::Detailed(DetailedCellInput {
                        value: Some(ValueLiteral::String("Salaries".into())),
                        indent: Some(2),
                        ..Default::default()
                    }),
                );
                map.insert(ColId::from("val"), CellInput::number(100.0));
                map
            }),
            RowSpec::new("r2").with_cells({
                let mut map = IndexMap::new();
                map.insert(ColId::from("line_item"), CellInput::string("Revenue"));
                map.insert(ColId::from("val"), CellInput::number(200.0));
                map
            }),
        ],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 4);

    // r1 line_item: indent 2
    let r1_item = cells
        .iter()
        .find(|c| c.id.row.as_str() == "r1" && c.id.col.as_str() == "line_item")
        .unwrap();
    assert_eq!(r1_item.indent, 2);
    assert_eq!(
        r1_item.payload.as_literal(),
        Some(&ValueLiteral::String("Salaries".into()))
    );

    // r1 val: indent 0
    let r1_val = cells
        .iter()
        .find(|c| c.id.row.as_str() == "r1" && c.id.col.as_str() == "val")
        .unwrap();
    assert_eq!(r1_val.indent, 0);

    // r2 line_item: unindented literal defaults to 0
    let r2_item = cells
        .iter()
        .find(|c| c.id.row.as_str() == "r2" && c.id.col.as_str() == "line_item")
        .unwrap();
    assert_eq!(r2_item.indent, 0);
    assert_eq!(
        r2_item.payload.as_literal(),
        Some(&ValueLiteral::String("Revenue".into()))
    );

    // r2 val: indent 0
    let r2_val = cells
        .iter()
        .find(|c| c.id.row.as_str() == "r2" && c.id.col.as_str() == "val")
        .unwrap();
    assert_eq!(r2_val.indent, 0);
}

#[test]
fn test_scenario_12_independent_indentation_across_multiple_descriptor_columns() {
    let table = TableSpec {
        id: TableId::from("MultiDescTable"),
        title: "Multi Descriptor Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![
            ColumnSpec::descriptor("category", "Category"),
            ColumnSpec::descriptor("item", "Item"),
            ColumnSpec::new("amount"),
        ],
        rows: vec![RowSpec::new("r1").with_cells({
            let mut map = IndexMap::new();
            map.insert(
                ColId::from("category"),
                CellInput::Detailed(DetailedCellInput {
                    value: Some(ValueLiteral::String("Opex".into())),
                    indent: Some(1),
                    ..Default::default()
                }),
            );
            map.insert(
                ColId::from("item"),
                CellInput::Detailed(DetailedCellInput {
                    value: Some(ValueLiteral::String("Rent".into())),
                    indent: Some(2),
                    ..Default::default()
                }),
            );
            map.insert(ColId::from("amount"), CellInput::number(500.0));
            map
        })],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();

    let cells = expand_table(&symbols, &table).unwrap();
    assert_eq!(cells.len(), 3);

    let cat_cell = cells
        .iter()
        .find(|c| c.id.col.as_str() == "category")
        .unwrap();
    assert_eq!(cat_cell.indent, 1);

    let item_cell = cells.iter().find(|c| c.id.col.as_str() == "item").unwrap();
    assert_eq!(item_cell.indent, 2);

    let amount_cell = cells
        .iter()
        .find(|c| c.id.col.as_str() == "amount")
        .unwrap();
    assert_eq!(amount_cell.indent, 0);
}

#[test]
fn test_scenario_13_semantic_shade_inheritance_conflict_and_escape_hatch() {
    use f8_core::model::format::Shade;

    // 1. Column and row shade inheritance + row shade spanning descriptor and measure columns
    let table = TableSpec {
        id: TableId::from("ShadeTable"),
        title: "Shade Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![
            ColumnSpec::descriptor("label", "Line Item"),
            ColumnSpec::new("2023a").with_shade(Some(Shade::Muted)),
            ColumnSpec::new("stub").with_shade(Some(Shade::Alt)),
            ColumnSpec::new("2024e"),
        ],
        rows: vec![
            RowSpec::new("rev").with_expr("100").with_cells({
                let mut map = IndexMap::new();
                map.insert(ColId::from("label"), CellInput::string("Revenue"));
                map
            }),
            RowSpec::new("kpi")
                .with_shade(Some(Shade::Alt))
                .with_expr("50")
                .with_cells({
                    let mut map = IndexMap::new();
                    map.insert(ColId::from("label"), CellInput::string("KPI Band"));
                    // Escape hatch: clear shade at (kpi, 2023a) and override to Muted at (kpi, stub)
                    map.insert(
                        ColId::from("2023a"),
                        CellInput::Detailed(DetailedCellInput {
                            value: Some(ValueLiteral::Number(45.0)),
                            shade: Some(Shade::None),
                            ..Default::default()
                        }),
                    );
                    map.insert(
                        ColId::from("stub"),
                        CellInput::Detailed(DetailedCellInput {
                            value: Some(ValueLiteral::Number(48.0)),
                            shade: Some(Shade::Muted),
                            ..Default::default()
                        }),
                    );
                    map
                }),
        ],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();
    let cells = expand_table(&symbols, &table).unwrap();

    let find_shade = |r: &str, c: &str| {
        cells
            .iter()
            .find(|cell| cell.id.row.as_str() == r && cell.id.col.as_str() == c)
            .unwrap()
            .shade
    };

    // Row "rev" inherits column shades
    assert_eq!(find_shade("rev", "label"), None);
    assert_eq!(find_shade("rev", "2023a"), Some(Shade::Muted));
    assert_eq!(find_shade("rev", "stub"), Some(Shade::Alt));
    assert_eq!(find_shade("rev", "2024e"), None);

    // Row "kpi" spans descriptor ("label") and measure ("2024e") with Shade::Alt,
    // while point cell overrides at ("kpi", "2023a") -> None and ("kpi", "stub") -> Some(Shade::Muted)
    assert_eq!(find_shade("kpi", "label"), Some(Shade::Alt));
    assert_eq!(find_shade("kpi", "2023a"), None);
    assert_eq!(find_shade("kpi", "stub"), Some(Shade::Muted));
    assert_eq!(find_shade("kpi", "2024e"), Some(Shade::Alt));

    // 2. Symmetrical vector shade conflict when row and col specify differing active shades without cell override
    let conflict_table = TableSpec {
        id: TableId::from("ConflictTable"),
        title: "Conflict Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![ColumnSpec::new("c1").with_shade(Some(Shade::Alt))],
        rows: vec![
            RowSpec::new("r1")
                .with_shade(Some(Shade::Muted))
                .with_expr("10"),
        ],
        conditional_formats: Vec::new(),
    };
    let mut conflict_symbols = SymbolTable::new();
    conflict_symbols
        .register_table(SheetId::from("Model"), &conflict_table)
        .unwrap();
    let err = expand_table(&conflict_symbols, &conflict_table).unwrap_err();
    assert!(matches!(
        err,
        IrError::ShadeConflict {
            ref table,
            ref row,
            ref column,
            row_shade: Shade::Muted,
            col_shade: Shade::Alt,
        } if table.as_str() == "ConflictTable" && row.as_str() == "r1" && column.as_str() == "c1"
    ));

    // 3. Matching row and col shades succeed without conflict
    let matching_table = TableSpec {
        id: TableId::from("MatchingTable"),
        title: "Matching Table".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![ColumnSpec::new("c1").with_shade(Some(Shade::Muted))],
        rows: vec![
            RowSpec::new("r1")
                .with_shade(Some(Shade::Muted))
                .with_expr("10"),
        ],
        conditional_formats: Vec::new(),
    };
    let mut matching_symbols = SymbolTable::new();
    matching_symbols
        .register_table(SheetId::from("Model"), &matching_table)
        .unwrap();
    let matching_cells = expand_table(&matching_symbols, &matching_table).unwrap();
    assert_eq!(matching_cells[0].shade, Some(Shade::Muted));
}

#[test]
fn test_bold_style_composition_and_cell_overrides() {
    let mut data_row_cells = IndexMap::new();
    data_row_cells.insert(ColId::from("label"), CellInput::string("Base Row"));
    data_row_cells.insert(
        ColId::from("normal"),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(1.0)),
            style: Some(SemanticStyle::Bold),
            ..Default::default()
        }),
    );
    data_row_cells.insert(
        ColId::from("bold_col"),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(2.0)),
            style: Some(SemanticStyle::Data),
            ..Default::default()
        }),
    );

    let mut bold_row_cells = IndexMap::new();
    bold_row_cells.insert(ColId::from("label"), CellInput::string("Bold KPI"));
    bold_row_cells.insert(
        ColId::from("normal"),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(3.0)),
            style: Some(SemanticStyle::Data),
            ..Default::default()
        }),
    );

    let mut sub_row_cells = IndexMap::new();
    sub_row_cells.insert(ColId::from("label"), CellInput::string("Subtotal Row"));
    sub_row_cells.insert(
        ColId::from("normal"),
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(4.0)),
            style: Some(SemanticStyle::Bold),
            ..Default::default()
        }),
    );

    let mut total_row_cells = IndexMap::new();
    total_row_cells.insert(ColId::from("label"), CellInput::string("Total Row"));

    let table = TableSpec {
        id: TableId::from("BoldMatrix"),
        title: "Bold Matrix".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![
            ColumnSpec::descriptor("label", "Item"),
            ColumnSpec::new("normal"),
            ColumnSpec::new("bold_col").with_style(Some(SemanticStyle::Bold)),
            ColumnSpec::new("sub_col").with_style(Some(SemanticStyle::Subtotal)),
        ],
        rows: vec![
            RowSpec::new("r_data")
                .with_expr("10")
                .with_cells(data_row_cells),
            RowSpec::new("r_bold")
                .with_style(Some(SemanticStyle::Bold))
                .with_expr("20")
                .with_cells(bold_row_cells),
            RowSpec::new("r_sub")
                .with_style(Some(SemanticStyle::Subtotal))
                .with_expr("30")
                .with_cells(sub_row_cells),
            RowSpec::new("r_total")
                .with_style(Some(SemanticStyle::Total))
                .with_expr("40")
                .with_cells(total_row_cells),
        ],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table)
        .unwrap();
    let cells = expand_table(&symbols, &table).unwrap();

    let cell_of = |row: &str, col: &str| {
        cells
            .iter()
            .find(|c| c.id.row.as_str() == row && c.id.col.as_str() == col)
            .unwrap()
    };

    // 0D bold override on data row/col
    let c = cell_of("r_data", "normal");
    assert_eq!(
        (c.horizontal, c.vertical),
        (SemanticStyle::Bold, SemanticStyle::Data)
    );
    assert!(c.is_bold());

    // 0D data reset on bold column suppresses bold
    let c = cell_of("r_data", "bold_col");
    assert_eq!(
        (c.horizontal, c.vertical),
        (SemanticStyle::Data, SemanticStyle::Data)
    );
    assert!(!c.is_bold());

    // Descriptor cell inherits row Bold style
    let c = cell_of("r_bold", "label");
    assert_eq!(
        (c.horizontal, c.vertical),
        (SemanticStyle::Bold, SemanticStyle::Data)
    );
    assert!(c.is_bold());

    // 0D data reset on bold row suppresses bold
    let c = cell_of("r_bold", "normal");
    assert_eq!(
        (c.horizontal, c.vertical),
        (SemanticStyle::Data, SemanticStyle::Data)
    );
    assert!(!c.is_bold());

    // Bold row x Bold col and Bold row x Subtotal col compose orthogonally
    let c = cell_of("r_bold", "bold_col");
    assert_eq!(
        (c.horizontal, c.vertical),
        (SemanticStyle::Bold, SemanticStyle::Bold)
    );
    assert!(c.is_bold());
    let c = cell_of("r_bold", "sub_col");
    assert_eq!(
        (c.horizontal, c.vertical),
        (SemanticStyle::Bold, SemanticStyle::Subtotal)
    );
    assert!(c.is_bold());

    // Subtotal row is also bold via unified uses_bold_font(), and 0D Bold overrides horizontal subtotal
    let c = cell_of("r_sub", "label");
    assert_eq!(
        (c.horizontal, c.vertical),
        (SemanticStyle::Subtotal, SemanticStyle::Data)
    );
    assert!(c.is_bold());
    let c = cell_of("r_sub", "normal");
    assert_eq!(
        (c.horizontal, c.vertical),
        (SemanticStyle::Bold, SemanticStyle::Data)
    );
    assert!(c.is_bold());

    // Total row x Bold col keeps horizontal Total and vertical Bold
    let c = cell_of("r_total", "bold_col");
    assert_eq!(
        (c.horizontal, c.vertical),
        (SemanticStyle::Total, SemanticStyle::Bold)
    );
    assert!(c.is_bold());
}

#[test]
fn test_ir_model_error_preserves_typed_variant_and_diagnostic_table() {
    use f8_core::compiler::{CompilerError, ErrorDiagnostic};
    use f8_core::model::error::ModelError;
    use f8_core::model::manifest::{BandSpec, LaneSpec};

    // Sheet-scoped manifest error -> table: None
    let empty_band_manifest = ProjectManifest {
        model_name: "EmptyBandIr".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "S1".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: false,
            layout: Default::default(),
            print: None,
            bands: vec![BandSpec::new(Vec::<LaneSpec>::new())],
        }],
    };
    let band_err = expand_workbook(&empty_band_manifest, &[]).unwrap_err();
    assert_eq!(
        band_err,
        IrError::Model(ModelError::EmptyBand {
            sheet: "S1".to_string(),
            band_index: 0,
        })
    );
    assert!(matches!(
        CompilerError::from(band_err).diagnostic(),
        ErrorDiagnostic::SpecificationError { table: None, .. }
    ));

    // Table-scoped error via expand_workbook -> table: Some("ZeroCols")
    let mut zero_cols = TableSpec::new("ZeroCols", "ZeroCols");
    zero_cols.rows.push(RowSpec::new("r1"));
    let zero_col_manifest = ProjectManifest {
        model_name: "ZeroColIr".to_string(),
        theme: Default::default(),
        sheets: vec![SheetSpec {
            name: "S1".to_string(),
            tab_color: None,
            freeze_panes: None,
            show_gridlines: false,
            layout: Default::default(),
            print: None,
            bands: vec![BandSpec::single("ZeroCols")],
        }],
    };
    let col_err = expand_workbook(&zero_col_manifest, &[zero_cols]).unwrap_err();
    assert_eq!(
        col_err,
        IrError::Model(ModelError::EmptyColumns {
            table: TableId::from("ZeroCols"),
        })
    );
    assert!(matches!(
        CompilerError::from(col_err).diagnostic(),
        ErrorDiagnostic::SpecificationError {
            table: Some(ref t),
            ..
        } if t == "ZeroCols"
    ));

    // Table-scoped EmptyCellPayload via expand_table -> table: Some("BadCell")
    let mut cells = IndexMap::new();
    cells.insert(
        ColId::from("c1"),
        CellInput::Detailed(DetailedCellInput::default()),
    );
    let bad_cell_table = create_simple_table(
        "BadCell",
        &["c1"],
        vec![RowSpec::new("r1").with_cells(cells)],
    );
    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("S1"), &bad_cell_table)
        .unwrap();
    let cell_err = expand_table(&symbols, &bad_cell_table).unwrap_err();
    assert_eq!(
        cell_err,
        IrError::Model(ModelError::EmptyCellPayload {
            table: TableId::from("BadCell"),
            row: RowId::from("r1"),
            column: ColId::from("c1"),
        })
    );
    assert!(matches!(
        CompilerError::from(cell_err).diagnostic(),
        ErrorDiagnostic::SpecificationError {
            table: Some(ref t),
            ..
        } if t == "BadCell"
    ));
}

#[test]
fn test_descriptor_currency_tiers_and_row_isolation() {
    // Table A: table.currency = Some(Eur) with descriptor columns testing cell -> col -> table -> USD
    let table_eur = TableSpec {
        id: TableId::from("DescCurrencyEur"),
        title: "Descriptor Currency EUR".to_string(),
        subtitles: Vec::new(),
        currency: Some(CurrencyCode::Eur),
        collapsible: false,
        columns: vec![
            ColumnSpec::descriptor("d_unfmt", "Label"),
            ColumnSpec::descriptor("d_curr_tbl", "Table Curr")
                .with_format(Some(FormatPreset::Currency)),
            ColumnSpec::descriptor("d_curr_col", "Col Curr")
                .with_format(Some(FormatPreset::Currency))
                .with_currency(Some(CurrencyCode::Jpy)),
            ColumnSpec::new("m_val").with_header("Measure"),
        ],
        rows: vec![
            RowSpec::new("r1")
                .with_format(Some(FormatPreset::Currency))
                .with_currency(Some(CurrencyCode::Gbp))
                .with_cells({
                    let mut map = IndexMap::new();
                    map.insert(ColId::from("d_unfmt"), CellInput::string("Row 1"));
                    map.insert(ColId::from("d_curr_tbl"), CellInput::number(100.0));
                    map.insert(ColId::from("d_curr_col"), CellInput::number(200.0));
                    map.insert(ColId::from("m_val"), CellInput::number(300.0));
                    map
                }),
            RowSpec::new("r2")
                .with_format(Some(FormatPreset::Currency))
                .with_currency(Some(CurrencyCode::Gbp))
                .with_cells({
                    let mut map = IndexMap::new();
                    map.insert(
                        ColId::from("d_unfmt"),
                        CellInput::Detailed(DetailedCellInput {
                            value: Some(ValueLiteral::Number(400.0)),
                            format: Some(FormatPreset::Currency),
                            currency: Some(CurrencyCode::Chf),
                            ..Default::default()
                        }),
                    );
                    map.insert(
                        ColId::from("d_curr_tbl"),
                        CellInput::Detailed(DetailedCellInput {
                            value: Some(ValueLiteral::Number(500.0)),
                            currency: Some(CurrencyCode::Chf),
                            ..Default::default()
                        }),
                    );
                    map.insert(
                        ColId::from("d_curr_col"),
                        CellInput::Detailed(DetailedCellInput {
                            value: Some(ValueLiteral::Number(600.0)),
                            currency: Some(CurrencyCode::Chf),
                            ..Default::default()
                        }),
                    );
                    map.insert(ColId::from("m_val"), CellInput::number(700.0));
                    map
                }),
        ],
        conditional_formats: Vec::new(),
    };

    let mut symbols = SymbolTable::new();
    symbols
        .register_table(SheetId::from("Model"), &table_eur)
        .unwrap();
    let cells = expand_table(&symbols, &table_eur).unwrap();
    let cell_of = |row: &str, col: &str| {
        cells
            .iter()
            .find(|c| c.id.row.as_str() == row && c.id.col.as_str() == col)
            .unwrap()
    };

    // Unformatted descriptor isolates row format and currency
    assert_eq!(cell_of("r1", "d_unfmt").format, None);
    assert_eq!(cell_of("r1", "d_unfmt").currency, None);
    // Currency-formatted descriptor falls back to table currency (EUR), ignoring row GBP without conflict
    assert_eq!(
        cell_of("r1", "d_curr_tbl").format,
        Some(FormatPreset::Currency)
    );
    assert_eq!(
        cell_of("r1", "d_curr_tbl").currency,
        Some(CurrencyCode::Eur)
    );
    // Column currency (JPY) beats table EUR and ignores row GBP without conflict
    assert_eq!(
        cell_of("r1", "d_curr_col").currency,
        Some(CurrencyCode::Jpy)
    );
    // Measure column still uses row currency (GBP)
    assert_eq!(cell_of("r1", "m_val").currency, Some(CurrencyCode::Gbp));

    // 0D point currency (CHF) overrides unformatted, table-default, and column currency on descriptor axes
    assert_eq!(
        cell_of("r2", "d_unfmt").format,
        Some(FormatPreset::Currency)
    );
    assert_eq!(cell_of("r2", "d_unfmt").currency, Some(CurrencyCode::Chf));
    assert_eq!(
        cell_of("r2", "d_curr_tbl").currency,
        Some(CurrencyCode::Chf)
    );
    assert_eq!(
        cell_of("r2", "d_curr_col").currency,
        Some(CurrencyCode::Chf)
    );

    // Table B: table.currency = None -> currency-formatted descriptor defaults to USD (still ignoring row GBP)
    let table_usd = TableSpec {
        id: TableId::from("DescCurrencyUsd"),
        title: "Descriptor Currency USD".to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: vec![
            ColumnSpec::descriptor("d_curr", "USD Fallback")
                .with_format(Some(FormatPreset::Currency)),
        ],
        rows: vec![
            RowSpec::new("r1")
                .with_format(Some(FormatPreset::Currency))
                .with_currency(Some(CurrencyCode::Gbp))
                .with_cells({
                    let mut map = IndexMap::new();
                    map.insert(ColId::from("d_curr"), CellInput::number(1250.0));
                    map
                }),
        ],
        conditional_formats: Vec::new(),
    };
    let mut symbols_usd = SymbolTable::new();
    symbols_usd
        .register_table(SheetId::from("Model"), &table_usd)
        .unwrap();
    let usd_cells = expand_table(&symbols_usd, &table_usd).unwrap();
    assert_eq!(usd_cells[0].format, Some(FormatPreset::Currency));
    assert_eq!(usd_cells[0].currency, Some(CurrencyCode::Usd));
}

#[test]
fn test_cross_tier_0d_decimals_and_currency_validation() {
    use f8_core::compiler::{Compiler, CompilerError, ErrorDiagnostic};
    use f8_core::model::error::ModelError;
    use f8_core::model::manifest::BandSpec;

    let compile_err = |table: TableSpec| -> CompilerError {
        let manifest = ProjectManifest {
            model_name: "CrossTier0D".to_string(),
            theme: Default::default(),
            sheets: vec![SheetSpec {
                name: "S1".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: false,
                layout: Default::default(),
                print: None,
                bands: vec![BandSpec::single(table.id.clone())],
            }],
        };
        Compiler::compile(&manifest, &[table]).unwrap_err()
    };

    // 1. 0D cell_decimals against row-inherited Integer | Date | Text across numeric, text, formula, and Null payloads
    let payloads: Vec<(&str, DetailedCellInput)> = vec![
        (
            "number",
            DetailedCellInput {
                value: Some(ValueLiteral::Number(10.0)),
                decimals: Some(2),
                ..Default::default()
            },
        ),
        (
            "text",
            DetailedCellInput {
                value: Some(ValueLiteral::String("abc".to_string())),
                decimals: Some(2),
                ..Default::default()
            },
        ),
        (
            "formula",
            DetailedCellInput {
                expr: Some("1 + 1".to_string()),
                decimals: Some(2),
                ..Default::default()
            },
        ),
        (
            "null",
            DetailedCellInput {
                value: Some(ValueLiteral::Null),
                decimals: Some(2),
                ..Default::default()
            },
        ),
    ];

    for preset in [
        FormatPreset::Integer,
        FormatPreset::Date,
        FormatPreset::Text,
    ] {
        for (kind, detailed) in &payloads {
            // Row-inherited on measure column
            let mut row_tbl = TableSpec::new("RowPrec", "Row Prec");
            row_tbl.columns.push(ColumnSpec::new("c1"));
            row_tbl.rows.push(
                RowSpec::new("r1")
                    .with_format(Some(preset))
                    .with_cell("c1", CellInput::Detailed(detailed.clone())),
            );
            let mut sym = SymbolTable::new();
            sym.register_table(SheetId::from("S1"), &row_tbl).unwrap();
            let ir_err = expand_table(&sym, &row_tbl).unwrap_err();
            assert_eq!(
                ir_err,
                IrError::Model(ModelError::InvalidPrecisionForPreset {
                    table: TableId::from("RowPrec"),
                    context: "row 'r1', column 'c1' cell".to_string(),
                    preset,
                    decimals: 2,
                }),
                "row-inherited preset={preset}, payload={kind}"
            );
            let comp_err = compile_err(row_tbl);
            assert!(matches!(
                comp_err.diagnostic(),
                ErrorDiagnostic::SpecificationError { table: Some(ref t), .. } if t == "RowPrec"
            ));

            // Column-inherited on descriptor column
            let mut col_tbl = TableSpec::new("ColPrec", "Col Prec");
            col_tbl
                .columns
                .push(ColumnSpec::descriptor("d1", "D1").with_format(Some(preset)));
            col_tbl
                .rows
                .push(RowSpec::new("r1").with_cell("d1", CellInput::Detailed(detailed.clone())));
            let mut sym = SymbolTable::new();
            sym.register_table(SheetId::from("S1"), &col_tbl).unwrap();
            let ir_err = expand_table(&sym, &col_tbl).unwrap_err();
            assert_eq!(
                ir_err,
                IrError::Model(ModelError::InvalidPrecisionForPreset {
                    table: TableId::from("ColPrec"),
                    context: "row 'r1', column 'd1' cell".to_string(),
                    preset,
                    decimals: 2,
                }),
                "col-inherited preset={preset}, payload={kind}"
            );
        }
    }

    // 2. 0D cell_currency against non-currency resolved presets (row-inherited and col-inherited)
    for preset in [
        FormatPreset::Percentage,
        FormatPreset::Number,
        FormatPreset::Multiple,
        FormatPreset::BasisPoints,
        FormatPreset::Integer,
        FormatPreset::Date,
        FormatPreset::Text,
    ] {
        for detailed in [
            DetailedCellInput {
                value: Some(ValueLiteral::Number(10.0)),
                currency: Some(CurrencyCode::Eur),
                ..Default::default()
            },
            DetailedCellInput {
                value: Some(ValueLiteral::Null),
                currency: Some(CurrencyCode::Eur),
                ..Default::default()
            },
            DetailedCellInput {
                expr: Some("5".to_string()),
                currency: Some(CurrencyCode::Eur),
                ..Default::default()
            },
        ] {
            let mut tbl = TableSpec::new("RowCurr", "Row Curr");
            tbl.columns.push(ColumnSpec::new("c1"));
            tbl.rows.push(
                RowSpec::new("r1")
                    .with_format(Some(preset))
                    .with_cell("c1", CellInput::Detailed(detailed.clone())),
            );
            let mut sym = SymbolTable::new();
            sym.register_table(SheetId::from("S1"), &tbl).unwrap();
            let ir_err = expand_table(&sym, &tbl).unwrap_err();
            assert_eq!(
                ir_err,
                IrError::Model(ModelError::InvalidCurrencyForPreset {
                    table: TableId::from("RowCurr"),
                    context: "row 'r1', column 'c1' cell".to_string(),
                    preset,
                    currency: CurrencyCode::Eur,
                })
            );
            assert!(matches!(
                compile_err(tbl).diagnostic(),
                ErrorDiagnostic::SpecificationError { table: Some(ref t), .. } if t == "RowCurr"
            ));

            let mut col_tbl = TableSpec::new("ColCurr", "Col Curr");
            col_tbl
                .columns
                .push(ColumnSpec::new("c1").with_format(Some(preset)));
            col_tbl
                .rows
                .push(RowSpec::new("r1").with_cell("c1", CellInput::Detailed(detailed)));
            let mut sym = SymbolTable::new();
            sym.register_table(SheetId::from("S1"), &col_tbl).unwrap();
            assert!(matches!(
                expand_table(&sym, &col_tbl).unwrap_err(),
                IrError::Model(ModelError::InvalidCurrencyForPreset { preset: p, .. }) if p == preset
            ));
        }
    }

    // 3. 0D cell_currency when effective_format is None (unformatted measure AND unformatted descriptor on Currency row)
    let mut unfmt_measure = TableSpec::new("UnfmtMeasureCurr", "Unfmt Measure");
    unfmt_measure.columns.push(ColumnSpec::new("c1"));
    unfmt_measure.rows.push(RowSpec::new("r1").with_cell(
        "c1",
        CellInput::Detailed(DetailedCellInput {
            value: Some(ValueLiteral::Number(10.0)),
            currency: Some(CurrencyCode::Eur),
            ..Default::default()
        }),
    ));
    let mut sym = SymbolTable::new();
    sym.register_table(SheetId::from("S1"), &unfmt_measure)
        .unwrap();
    let err_m = expand_table(&sym, &unfmt_measure).unwrap_err();
    assert_eq!(
        err_m,
        IrError::CurrencyRequiresCurrencyFormat {
            table: TableId::from("UnfmtMeasureCurr"),
            row: RowId::from("r1"),
            column: ColId::from("c1"),
            currency: CurrencyCode::Eur,
        }
    );
    assert!(matches!(
        compile_err(unfmt_measure).diagnostic(),
        ErrorDiagnostic::SpecificationError { table: Some(ref t), .. } if t == "UnfmtMeasureCurr"
    ));

    let mut unfmt_desc = TableSpec::new("UnfmtDescCurr", "Unfmt Desc");
    unfmt_desc
        .columns
        .push(ColumnSpec::descriptor("d1", "Descriptor"));
    unfmt_desc.rows.push(
        RowSpec::new("r1")
            .with_format(Some(FormatPreset::Currency))
            .with_cell(
                "d1",
                CellInput::Detailed(DetailedCellInput {
                    value: Some(ValueLiteral::Number(10.0)),
                    currency: Some(CurrencyCode::Eur),
                    ..Default::default()
                }),
            ),
    );
    let mut sym = SymbolTable::new();
    sym.register_table(SheetId::from("S1"), &unfmt_desc)
        .unwrap();
    let err_d = expand_table(&sym, &unfmt_desc).unwrap_err();
    assert_eq!(
        err_d,
        IrError::CurrencyRequiresCurrencyFormat {
            table: TableId::from("UnfmtDescCurr"),
            row: RowId::from("r1"),
            column: ColId::from("d1"),
            currency: CurrencyCode::Eur,
        }
    );
    assert!(matches!(
        compile_err(unfmt_desc).diagnostic(),
        ErrorDiagnostic::SpecificationError { table: Some(ref t), .. } if t == "UnfmtDescCurr"
    ));

    // 4. Positive cases: 0D cell_format switching away clears inherited 1D currency/decimals cleanly,
    //    and unformatted descriptor cell on Integer row with cell_decimals succeeds via descriptor isolation.
    let mut ok_tbl = TableSpec::new("ValidCrossTier", "Valid Cross Tier");
    ok_tbl.columns.push(ColumnSpec::descriptor("d1", "Desc"));
    ok_tbl.columns.push(ColumnSpec::new("c1"));
    ok_tbl
        .columns
        .push(ColumnSpec::new("c_int").with_format(Some(FormatPreset::Integer)));
    ok_tbl.rows.push(
        RowSpec::new("r_curr")
            .with_format(Some(FormatPreset::Currency))
            .with_decimals(Some(2))
            .with_currency(Some(CurrencyCode::Eur))
            .with_cell("d1", "Row Curr")
            .with_cell(
                "c1",
                CellInput::Detailed(DetailedCellInput {
                    value: Some(ValueLiteral::Number(2025.0)),
                    format: Some(FormatPreset::Integer),
                    ..Default::default()
                }),
            )
            .with_cell(
                "c_int",
                CellInput::Detailed(DetailedCellInput {
                    value: Some(ValueLiteral::Number(0.5)),
                    format: Some(FormatPreset::Percentage),
                    ..Default::default()
                }),
            ),
    );
    ok_tbl.rows.push(
        RowSpec::new("r_int")
            .with_format(Some(FormatPreset::Integer))
            .with_cell(
                "d1",
                CellInput::Detailed(DetailedCellInput {
                    value: Some(ValueLiteral::Number(12.34)),
                    decimals: Some(2),
                    ..Default::default()
                }),
            )
            .with_cell("c1", 10.0)
            .with_cell("c_int", 20.0),
    );

    let mut sym = SymbolTable::new();
    sym.register_table(SheetId::from("S1"), &ok_tbl).unwrap();
    let expanded = expand_table(&sym, &ok_tbl).unwrap();
    let get = |r: &str, c: &str| {
        expanded
            .iter()
            .find(|n| n.id.row.as_str() == r && n.id.col.as_str() == c)
            .unwrap()
    };

    // 0D format override to Integer clears inherited currency & decimals
    assert_eq!(get("r_curr", "c1").format, Some(FormatPreset::Integer));
    assert_eq!(get("r_curr", "c1").decimals, None);
    assert_eq!(get("r_curr", "c1").currency, None);

    // 0D format override to Percentage clears inherited currency, keeps inherited decimals
    assert_eq!(
        get("r_curr", "c_int").format,
        Some(FormatPreset::Percentage)
    );
    assert_eq!(get("r_curr", "c_int").decimals, Some(2));
    assert_eq!(get("r_curr", "c_int").currency, None);

    // Unformatted descriptor cell on Integer row with cell_decimals=Some(2) succeeds
    assert_eq!(get("r_int", "d1").format, None);
    assert_eq!(get("r_int", "d1").decimals, Some(2));
}
