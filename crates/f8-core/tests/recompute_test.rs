#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use indexmap::IndexMap;

use f8_core::compiler::eval::EvalError;
use f8_core::compiler::ir::CellId;
use f8_core::compiler::{
    CheckOptions, CompiledModel, Compiler, CompilerError, DiagnosticCode, DiagnosticFilter,
    DiagnosticSeverity, InspectionError, RecomputedModel, RuntimeErrorOrigin,
};
use f8_core::functions::error::FunctionError;
use f8_core::functions::registry::FunctionRegistry;
use f8_core::functions::traits::{
    EvalContext, ExcelFunction, FunctionArg, FunctionCategory, ParamKind, ParamType, ParameterDef,
};
use f8_core::model::error::ModelError;
use f8_core::model::format::{CurrencyCode, FormatPreset};
use f8_core::model::id::{ColId, RowId, TableId};
use f8_core::model::manifest::{BandSpec, LaneSpec, ProjectManifest, SheetSpec};
use f8_core::model::table::{
    CellInput, ColumnSpec, DetailedCellInput, RowSpec, TableSpec, ValueLiteral,
};
use f8_core::value::{CellValue, ExcelError, TypeError, ValueType};

fn make_sheet(name: &str, tables: &[&str]) -> SheetSpec {
    SheetSpec {
        name: name.into(),
        tab_color: None,
        freeze_panes: None,
        show_gridlines: true,
        layout: Default::default(),
        print: None,
        bands: SheetSpec::stacked_bands(tables.iter().copied()),
    }
}

fn make_table(id: &str, cols: Vec<ColumnSpec>, rows: Vec<RowSpec>) -> TableSpec {
    TableSpec {
        id: TableId::from(id),
        title: id.to_string(),
        subtitles: Vec::new(),
        currency: None,
        collapsible: false,
        columns: cols,
        rows,
        conditional_formats: Vec::new(),
    }
}

fn manifest_single_sheet(sheet: &str, tables: &[&str]) -> ProjectManifest {
    ProjectManifest {
        model_name: "RecomputeTest".into(),
        theme: Default::default(),
        sheets: vec![make_sheet(sheet, tables)],
    }
}

fn patch_tables(
    tables: &[TableSpec],
    overrides: &IndexMap<CellId, ValueLiteral>,
) -> Vec<TableSpec> {
    let mut patched = tables.to_vec();
    for table in &mut patched {
        for row in &mut table.rows {
            let RowSpec::Data(data_row) = row else {
                continue;
            };
            for col in &table.columns {
                let ColumnSpec::Data(data_col) = col else {
                    continue;
                };
                let cid = CellId::new(table.id.clone(), data_row.id.clone(), data_col.id.clone());
                if let Some(lit) = overrides.get(&cid) {
                    match data_row.cells.get_mut(&data_col.id) {
                        Some(CellInput::Detailed(detail)) => {
                            detail.value = Some(lit.clone());
                            detail.expr = None;
                        }
                        Some(CellInput::Literal(_)) | None => {
                            data_row
                                .cells
                                .insert(data_col.id.clone(), CellInput::Literal(lit.clone()));
                        }
                    }
                }
            }
        }
    }
    patched
}

fn assert_cell_value_bits_eq(actual: &CellValue, expected: &CellValue, cid: &CellId) {
    if let (CellValue::Number(a), CellValue::Number(b)) = (actual, expected) {
        assert_eq!(
            a.to_bits(),
            b.to_bits(),
            "bit mismatch at {cid}: actual={a:?} ({:#x}), expected={b:?} ({:#x})",
            a.to_bits(),
            b.to_bits()
        );
        return;
    }
    assert_eq!(actual, expected, "value mismatch at {cid}");
}

fn assert_full_parity(
    recomputed: &RecomputedModel,
    manifest: &ProjectManifest,
    base_tables: &[TableSpec],
    effective_overrides: &IndexMap<CellId, ValueLiteral>,
    registry: &FunctionRegistry,
) {
    let patched = patch_tables(base_tables, effective_overrides);
    let fresh = Compiler::compile_with_registry(manifest, &patched, registry)
        .expect("fresh compile of patched spec succeeds");

    for (cid, _) in fresh.grid.iter() {
        let actual_val = recomputed
            .cell_value(&cid.table, &cid.row, &cid.col)
            .expect("recomputed cell_value");
        let fresh_val = fresh
            .cell_value(&cid.table, &cid.row, &cid.col)
            .expect("fresh cell_value");
        assert_cell_value_bits_eq(&actual_val, &fresh_val, cid);

        let actual_fmt = recomputed
            .cell_formatted(&cid.table, &cid.row, &cid.col)
            .expect("recomputed cell_formatted");
        let fresh_fmt = fresh
            .cell_formatted(&cid.table, &cid.row, &cid.col)
            .expect("fresh cell_formatted");
        assert_eq!(actual_fmt, fresh_fmt, "formatted mismatch at {cid}");
    }

    assert_eq!(recomputed.errors(), fresh.errors());
}

#[test]
fn test_scenario_1_literal_driver_override_and_full_compile_parity() {
    let manifest = ProjectManifest {
        model_name: "MultiTableParity".into(),
        theme: Default::default(),
        sheets: vec![
            SheetSpec {
                name: "Inputs".into(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: vec![BandSpec {
                    lanes: vec![LaneSpec {
                        tables: vec![TableId::from("Drivers"), TableId::from("Unrelated")],
                        table_gap: None,
                    }],
                    gap: None,
                    lane_gap: None,
                    page_break_before: false,
                }],
            },
            make_sheet("Summary", &["Income"]),
        ],
    };

    let drivers = make_table(
        "Drivers",
        vec![
            ColumnSpec::descriptor("item", "Driver"),
            ColumnSpec::new("val"),
        ],
        vec![
            RowSpec::new("price")
                .with_cell("item", CellInput::string("Unit Price"))
                .with_cell("val", CellInput::number(50.0)),
            RowSpec::new("volume")
                .with_cell("item", CellInput::string("Units"))
                .with_cell("val", CellInput::number(100.0)),
            RowSpec::new("tax_rate")
                .with_cell("item", CellInput::string("Tax Rate"))
                .with_cell("val", CellInput::number(0.25)),
        ],
    );

    let unrelated = make_table(
        "Unrelated",
        vec![ColumnSpec::new("val")],
        vec![RowSpec::new("const_row").with_cell("val", CellInput::number(999.0))],
    );

    let income = make_table(
        "Income",
        vec![ColumnSpec::new("y1"), ColumnSpec::new("y2")],
        vec![
            RowSpec::new("revenue")
                .with_cell(
                    "y1",
                    CellInput::formula(
                        "Drivers[\"price\", \"val\"] * Drivers[\"volume\", \"val\"]",
                    ),
                )
                .with_cell(
                    "y2",
                    CellInput::formula("Income[\"revenue\", col.prev(1)] * 1.1"),
                ),
            RowSpec::new("tax")
                .with_expr("Income[\"revenue\", @col] * Drivers[\"tax_rate\", \"val\"]"),
            RowSpec::new("net_income")
                .with_expr("Income[\"revenue\", @col] - Income[\"tax\", @col]"),
        ],
    );

    let tables = vec![drivers, unrelated, income];
    let compiled = Arc::new(Compiler::compile(&manifest, &tables).expect("compile base"));

    let mut overrides = IndexMap::new();
    overrides.insert(
        CellId::new("Drivers", "price", "val"),
        ValueLiteral::Number(75.0),
    );
    overrides.insert(
        CellId::new("Drivers", "tax_rate", "val"),
        ValueLiteral::Number(0.20),
    );

    let recomputed = compiled.recompute(&overrides).expect("recompute succeeds");

    assert_full_parity(
        &recomputed,
        &manifest,
        &tables,
        &overrides,
        FunctionRegistry::standard_ref(),
    );

    // Verify computed outputs explicitly
    assert_eq!(
        recomputed
            .cell_value(
                &TableId::from("Income"),
                &RowId::from("revenue"),
                &ColId::from("y1")
            )
            .unwrap(),
        CellValue::Number(7500.0)
    );
    assert_eq!(
        recomputed
            .cell_value(
                &TableId::from("Income"),
                &RowId::from("net_income"),
                &ColId::from("y1")
            )
            .unwrap(),
        CellValue::Number(6000.0)
    );
    assert_eq!(
        recomputed
            .cell_value(
                &TableId::from("Unrelated"),
                &RowId::from("const_row"),
                &ColId::from("val")
            )
            .unwrap(),
        CellValue::Number(999.0)
    );

    // Base compiled model must remain completely immutable
    assert_eq!(
        compiled
            .cell_value(
                &TableId::from("Drivers"),
                &RowId::from("price"),
                &ColId::from("val")
            )
            .unwrap(),
        CellValue::Number(50.0)
    );
    assert_eq!(
        compiled
            .cell_value(
                &TableId::from("Income"),
                &RowId::from("revenue"),
                &ColId::from("y1")
            )
            .unwrap(),
        CellValue::Number(5000.0)
    );
    assert_eq!(
        compiled
            .cell_value(
                &TableId::from("Income"),
                &RowId::from("net_income"),
                &ColId::from("y1")
            )
            .unwrap(),
        CellValue::Number(3750.0)
    );
}

#[test]
fn test_scenario_2_formula_cell_pinning() {
    let manifest = manifest_single_sheet("S1", &["Chain"]);
    let table = make_table(
        "Chain",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("b").with_expr("Chain[\"a\", @col] * 2"),
            RowSpec::new("c").with_expr("Chain[\"b\", @col] + 5"),
        ],
    );
    let tables = vec![table];
    let compiled = Arc::new(Compiler::compile(&manifest, &tables).expect("compile"));

    // Base: a=10, b=20, c=25
    let mut overrides = IndexMap::new();
    overrides.insert(CellId::new("Chain", "b", "c1"), ValueLiteral::Number(100.0));

    let recomputed = compiled.recompute(&overrides).expect("pin formula cell b");
    assert_eq!(
        recomputed
            .cell_value(
                &TableId::from("Chain"),
                &RowId::from("a"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Number(10.0)
    );
    assert_eq!(
        recomputed
            .cell_value(
                &TableId::from("Chain"),
                &RowId::from("b"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Number(100.0)
    );
    assert_eq!(
        recomputed
            .cell_value(
                &TableId::from("Chain"),
                &RowId::from("c"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Number(105.0)
    );

    assert_full_parity(
        &recomputed,
        &manifest,
        &tables,
        &overrides,
        FunctionRegistry::standard_ref(),
    );
}

#[test]
fn test_scenario_3_chained_recompute_and_pin_isolation() {
    let manifest = manifest_single_sheet("S1", &["Diamond"]);
    let table = make_table(
        "Diamond",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("b").with_expr("Diamond[\"a\", @col] * 2"),
            RowSpec::new("d").with_expr("Diamond[\"a\", @col] * 3"),
            RowSpec::new("c").with_expr("Diamond[\"b\", @col] + Diamond[\"d\", @col]"),
        ],
    );
    let tables = vec![table];
    let compiled = Arc::new(Compiler::compile(&manifest, &tables).expect("compile"));

    // r1 = compiled.recompute({ b: 50 })
    let mut o1 = IndexMap::new();
    o1.insert(
        CellId::new("Diamond", "b", "c1"),
        ValueLiteral::Number(50.0),
    );
    let r1 = compiled.recompute(&o1).expect("r1");

    // r2 = r1.recompute({ a: 100 }) -> b stays pinned at 50, d=300, c=350
    let mut o2 = IndexMap::new();
    o2.insert(
        CellId::new("Diamond", "a", "c1"),
        ValueLiteral::Number(100.0),
    );
    let r2 = r1.recompute(&o2).expect("r2");

    let mut effective_r2 = o1.clone();
    effective_r2.extend(o2.clone());
    assert_full_parity(
        &r2,
        &manifest,
        &tables,
        &effective_r2,
        FunctionRegistry::standard_ref(),
    );
    assert_eq!(
        r2.cell_value(
            &TableId::from("Diamond"),
            &RowId::from("b"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(50.0)
    );
    assert_eq!(
        r2.cell_value(
            &TableId::from("Diamond"),
            &RowId::from("d"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(300.0)
    );
    assert_eq!(
        r2.cell_value(
            &TableId::from("Diamond"),
            &RowId::from("c"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(350.0)
    );

    // r3 = r1.recompute({ b: 60 }) -> b=60, d=30, c=90
    let mut o3 = IndexMap::new();
    o3.insert(
        CellId::new("Diamond", "b", "c1"),
        ValueLiteral::Number(60.0),
    );
    let r3 = r1.recompute(&o3).expect("r3");
    assert_full_parity(
        &r3,
        &manifest,
        &tables,
        &o3,
        FunctionRegistry::standard_ref(),
    );
    assert_eq!(
        r3.cell_value(
            &TableId::from("Diamond"),
            &RowId::from("b"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(60.0)
    );
    assert_eq!(
        r3.cell_value(
            &TableId::from("Diamond"),
            &RowId::from("c"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(90.0)
    );

    // r4 = r2.recompute({ a: 10 }) -> re-overriding back to base value updates d=30, c=80 while keeping b=50
    let mut o4 = IndexMap::new();
    o4.insert(
        CellId::new("Diamond", "a", "c1"),
        ValueLiteral::Number(10.0),
    );
    let r4 = r2.recompute(&o4).expect("r4");
    let mut effective_r4 = effective_r2.clone();
    effective_r4.extend(o4);
    assert_full_parity(
        &r4,
        &manifest,
        &tables,
        &effective_r4,
        FunctionRegistry::standard_ref(),
    );

    // r1 and compiled remain unchanged
    assert_eq!(
        r1.cell_value(
            &TableId::from("Diamond"),
            &RowId::from("a"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(10.0)
    );
    assert_eq!(
        r1.cell_value(
            &TableId::from("Diamond"),
            &RowId::from("b"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(50.0)
    );
    assert_eq!(
        r1.cell_value(
            &TableId::from("Diamond"),
            &RowId::from("c"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(80.0)
    );
    assert_eq!(
        compiled
            .cell_value(
                &TableId::from("Diamond"),
                &RowId::from("c"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Number(50.0)
    );
}

#[test]
fn test_scenario_4_noop_pin_persistence_neg_zero_and_empty_overrides() {
    let manifest = manifest_single_sheet("S1", &["Z"]);
    let table = make_table(
        "Z",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(0.0)),
            RowSpec::new("b").with_expr("Z[\"a\", @col] * 2"),
            RowSpec::new("c").with_expr("Z[\"b\", @col] + 5"),
        ],
    );
    let tables = vec![table];
    let compiled = Arc::new(Compiler::compile(&manifest, &tables).expect("compile"));

    // r1 pins formula b (currently 0.0) to -0.0 -> normalized positive 0.0
    let mut o1 = IndexMap::new();
    o1.insert(CellId::new("Z", "b", "c1"), ValueLiteral::Number(-0.0));
    let r1 = compiled.recompute(&o1).expect("r1");

    let b_val = r1
        .cell_value(&TableId::from("Z"), &RowId::from("b"), &ColId::from("c1"))
        .unwrap();
    let CellValue::Number(n) = b_val else {
        panic!("expected Number(0.0), got {b_val:?}");
    };
    assert_eq!(
        n.to_bits(),
        0.0_f64.to_bits(),
        "expected positive 0.0, got {n:?}"
    );

    // r2 changes upstream a = 10.0 -> b MUST stay pinned at 0.0 and c MUST stay 5.0
    let mut o2 = IndexMap::new();
    o2.insert(CellId::new("Z", "a", "c1"), ValueLiteral::Number(10.0));
    let r2 = r1.recompute(&o2).expect("r2");

    let b_val2 = r2
        .cell_value(&TableId::from("Z"), &RowId::from("b"), &ColId::from("c1"))
        .unwrap();
    let CellValue::Number(n2) = b_val2 else {
        panic!("expected Number(0.0), got {b_val2:?}");
    };
    assert_eq!(n2.to_bits(), 0.0_f64.to_bits());
    assert_eq!(
        r2.cell_value(&TableId::from("Z"), &RowId::from("c"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(5.0)
    );

    // Same-call simultaneous override of upstream a and no-op pin b also preserves pin barrier
    let mut o_both = IndexMap::new();
    o_both.insert(CellId::new("Z", "a", "c1"), ValueLiteral::Number(10.0));
    o_both.insert(CellId::new("Z", "b", "c1"), ValueLiteral::Number(-0.0));
    let r_both = compiled.recompute(&o_both).expect("r_both");
    assert_eq!(
        r_both
            .cell_value(&TableId::from("Z"), &RowId::from("b"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(0.0)
    );
    assert_eq!(
        r_both
            .cell_value(&TableId::from("Z"), &RowId::from("c"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(5.0)
    );

    // Empty overrides matches compiled across all cells
    let r0 = compiled
        .recompute(&IndexMap::new())
        .expect("empty recompute");
    assert_full_parity(
        &r0,
        &manifest,
        &tables,
        &IndexMap::new(),
        FunctionRegistry::standard_ref(),
    );
}

#[test]
fn test_scenario_5_runtime_domain_errors_and_canonical_error_order() {
    let manifest = ProjectManifest {
        model_name: "ErrorsModel".into(),
        theme: Default::default(),
        sheets: vec![make_sheet("SheetA", &["TA"]), make_sheet("SheetB", &["TB"])],
    };

    let ta = make_table(
        "TA",
        vec![ColumnSpec::new("c1"), ColumnSpec::new("c2")],
        vec![
            RowSpec::new("num")
                .with_cell("c1", CellInput::number(10.0))
                .with_cell("c2", CellInput::number(20.0)),
            RowSpec::new("denom")
                .with_cell("c1", CellInput::number(2.0))
                .with_cell("c2", CellInput::number(0.0)), // base #DIV/0! in c2
            RowSpec::new("ratio").with_expr("TA[\"num\", @col] / TA[\"denom\", @col]"),
        ],
    );

    let tb = make_table(
        "TB",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("x").with_cell("c1", CellInput::number(4.0)),
            RowSpec::new("log_x").with_expr("LN(TB[\"x\", @col])"),
        ],
    );

    let tables = vec![ta, tb];
    let compiled = Arc::new(Compiler::compile(&manifest, &tables).expect("compile"));

    // Base has 1 error: TA[ratio, c2]
    assert_eq!(compiled.errors().len(), 1);
    assert_eq!(
        compiled.errors()[0].coordinate,
        CellId::new("TA", "ratio", "c2")
    );

    // Introduce #DIV/0! in TA[ratio, c1] and #NUM! in TB[log_x, c1]
    let mut o_err = IndexMap::new();
    o_err.insert(CellId::new("TA", "denom", "c1"), ValueLiteral::Number(0.0));
    o_err.insert(CellId::new("TB", "x", "c1"), ValueLiteral::Number(-1.0));
    let r_err = compiled.recompute(&o_err).expect("domain errors succeed");

    assert_eq!(
        r_err
            .cell_value(
                &TableId::from("TA"),
                &RowId::from("ratio"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Error(ExcelError::Div0)
    );
    assert_eq!(
        r_err
            .cell_formatted(
                &TableId::from("TA"),
                &RowId::from("ratio"),
                &ColId::from("c1")
            )
            .unwrap(),
        "#DIV/0!"
    );

    let errs = r_err.errors();
    let coords: Vec<CellId> = errs.iter().map(|e| e.coordinate.clone()).collect();
    assert_eq!(
        coords,
        vec![
            CellId::new("TA", "ratio", "c1"),
            CellId::new("TA", "ratio", "c2"),
            CellId::new("TB", "log_x", "c1"),
        ]
    );
    assert_eq!(errs[0].error, ExcelError::Div0);
    assert_eq!(errs[1].error, ExcelError::Div0);
    assert_eq!(errs[2].error, ExcelError::Num);
    assert_full_parity(
        &r_err,
        &manifest,
        &tables,
        &o_err,
        FunctionRegistry::standard_ref(),
    );

    // Clear base #DIV/0! by setting TA[denom, c2] = 4.0
    let mut o_clear = IndexMap::new();
    o_clear.insert(CellId::new("TA", "denom", "c2"), ValueLiteral::Number(4.0));
    let r_clear = compiled.recompute(&o_clear).expect("clear error");
    assert!(r_clear.errors().is_empty());
    assert_eq!(
        r_clear
            .cell_value(
                &TableId::from("TA"),
                &RowId::from("ratio"),
                &ColId::from("c2")
            )
            .unwrap(),
        CellValue::Number(5.0)
    );

    // Pinning an error-producing formula cell directly clears the error
    let mut o_pin_err = IndexMap::new();
    o_pin_err.insert(CellId::new("TA", "ratio", "c2"), ValueLiteral::Number(42.0));
    let r_pin_err = compiled.recompute(&o_pin_err).expect("pin error cell");
    assert!(r_pin_err.errors().is_empty());
    assert_eq!(
        r_pin_err
            .cell_value(
                &TableId::from("TA"),
                &RowId::from("ratio"),
                &ColId::from("c2")
            )
            .unwrap(),
        CellValue::Number(42.0)
    );
}

#[test]
fn test_scenario_6_type_changing_and_null_overrides_stage_a_and_stage_b() {
    // 6a. Arithmetic, dormant IF branch, AllowInSlice SUM, and lazy IF over Null
    let manifest = manifest_single_sheet("S1", &["T"]);
    let table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("x").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("y").with_cell("c1", CellInput::number(20.0)),
            RowSpec::new("null_cell").with_cell("c1", CellInput::null()),
            RowSpec::new("flag").with_cell("c1", CellInput::boolean(false)),
            RowSpec::new("arith").with_expr("T[\"x\", @col] + 1"),
            RowSpec::new("dormant").with_expr("IF(TRUE, 1, T[\"x\", @col])"),
            RowSpec::new("opt").with_expr("SUM(T[\"x\"..\"y\", @col])"),
            RowSpec::new("lazy").with_expr("IF(T[\"flag\", @col], T[\"null_cell\", @col], 5)"),
        ],
    );
    let compiled = Arc::new(Compiler::compile(&manifest, &[table]).expect("compile"));

    // Overriding x to "bad" fails Stage A (never silently #VALUE!)
    let mut o_str = IndexMap::new();
    o_str.insert(
        CellId::new("T", "x", "c1"),
        ValueLiteral::String("bad".into()),
    );
    let err = compiled.recompute(&o_str).unwrap_err();
    assert!(matches!(
        err,
        CompilerError::Eval(EvalError::Type {
            ref cell,
            source: TypeError::InvalidOperandType {
                expected: ValueType::Number,
                found: ValueType::Text,
                ..
            },
        }) if **cell == CellId::new("T", "arith", "c1")
    ));

    // Overriding x to Null into arithmetic fails Stage B with EmptyOperand
    let mut o_null = IndexMap::new();
    o_null.insert(CellId::new("T", "x", "c1"), ValueLiteral::Null);
    let err_null = compiled.recompute(&o_null).unwrap_err();
    assert!(matches!(
        err_null,
        CompilerError::Eval(EvalError::Type {
            source: TypeError::EmptyOperand { .. },
            ..
        })
    ));

    // Flipping flag = true activates dormant Null in IF -> fails Stage B with EmptyArgument
    let mut o_flag = IndexMap::new();
    o_flag.insert(CellId::new("T", "flag", "c1"), ValueLiteral::Boolean(true));
    let err_lazy = compiled.recompute(&o_flag).unwrap_err();
    assert!(matches!(
        err_lazy,
        CompilerError::Eval(EvalError::Type {
            source: TypeError::EmptyArgument { .. },
            ..
        })
    ));

    // 6b. Dormant-only branch type violation still caught by incremental Stage A
    let dormant_only = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("x").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("dormant").with_expr("IF(TRUE, 1, T[\"x\", @col])"),
        ],
    );
    let compiled_dormant =
        Arc::new(Compiler::compile(&manifest, &[dormant_only]).expect("compile dormant"));
    let err_dormant = compiled_dormant.recompute(&o_str).unwrap_err();
    assert!(matches!(
        err_dormant,
        CompilerError::Eval(EvalError::Type {
            source: TypeError::IncompatibleBranchTypes { .. },
            ..
        })
    ));

    // 6c. AllowInSlice SUM: overriding Null -> Number and Number -> Null both succeed with compile parity
    let slice_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("x").with_cell("c1", CellInput::null()),
            RowSpec::new("y").with_cell("c1", CellInput::number(20.0)),
            RowSpec::new("opt").with_expr("SUM(T[\"x\"..\"y\", @col])"),
        ],
    );
    let slice_tables = vec![slice_table];
    let compiled_slice = Arc::new(Compiler::compile(&manifest, &slice_tables).expect("compile"));
    assert_eq!(
        compiled_slice
            .cell_value(&TableId::from("T"), &RowId::from("opt"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(20.0)
    );

    let mut o_fill = IndexMap::new();
    o_fill.insert(CellId::new("T", "x", "c1"), ValueLiteral::Number(15.0));
    let r_fill = compiled_slice
        .recompute(&o_fill)
        .expect("Null -> Number in SUM");
    assert_full_parity(
        &r_fill,
        &manifest,
        &slice_tables,
        &o_fill,
        FunctionRegistry::standard_ref(),
    );

    let mut o_clear = IndexMap::new();
    o_clear.insert(CellId::new("T", "y", "c1"), ValueLiteral::Null);
    let r_clear = r_fill.recompute(&o_clear).expect("Number -> Null in SUM");
    let mut eff = o_fill.clone();
    eff.extend(o_clear);
    assert_full_parity(
        &r_clear,
        &manifest,
        &slice_tables,
        &eff,
        FunctionRegistry::standard_ref(),
    );

    // 6d. Critical Some(_) -> None overlay shadowing test:
    // Base has a=10 (Some(Number)), b=20 (Some(Number)), pick=IF(FALSE, a, b).
    // Overriding { a: Null, b: "hello" } MUST shadow a's base Some(Number) with overlaid None so
    // IF(FALSE, None, Some(Text)) unifies cleanly to Some(Text) == "hello" (matching fresh compile).
    let shadow_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("b").with_cell("c1", CellInput::number(20.0)),
            RowSpec::new("pick").with_expr("IF(FALSE, T[\"a\", @col], T[\"b\", @col])"),
        ],
    );
    let shadow_tables = vec![shadow_table];
    let compiled_shadow = Arc::new(Compiler::compile(&manifest, &shadow_tables).expect("compile"));

    let mut o_shadow = IndexMap::new();
    o_shadow.insert(CellId::new("T", "a", "c1"), ValueLiteral::Null);
    o_shadow.insert(
        CellId::new("T", "b", "c1"),
        ValueLiteral::String("hello".into()),
    );
    let r_shadow = compiled_shadow
        .recompute(&o_shadow)
        .expect("overlaid Null shadows base Some(Number)");
    assert_eq!(
        r_shadow
            .cell_value(
                &TableId::from("T"),
                &RowId::from("pick"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Text("hello".into())
    );
    assert_full_parity(
        &r_shadow,
        &manifest,
        &shadow_tables,
        &o_shadow,
        FunctionRegistry::standard_ref(),
    );

    // Chaining a=99 (Some(Number)) while b stays "hello" (Some(Text)) must fail Stage A
    let mut o_conflict = IndexMap::new();
    o_conflict.insert(CellId::new("T", "a", "c1"), ValueLiteral::Number(99.0));
    let err_conflict = r_shadow.recompute(&o_conflict).unwrap_err();
    assert!(matches!(
        err_conflict,
        CompilerError::Eval(EvalError::Type {
            source: TypeError::IncompatibleBranchTypes { .. },
            ..
        })
    ));

    // 6e. Transitive Stage A propagation + pin barrier skipping Stage A on pinned formula
    let prop_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("b").with_expr("IF(TRUE, T[\"a\", @col], T[\"a\", @col])"),
            RowSpec::new("c").with_expr("T[\"b\", @col] + 1"),
        ],
    );
    let prop_tables = vec![prop_table];
    let compiled_prop = Arc::new(Compiler::compile(&manifest, &prop_tables).expect("compile"));

    // Without pinning b, overriding a="txt" synthesizes b: Some(Text) and fails Stage A at c
    let mut o_txt = IndexMap::new();
    o_txt.insert(
        CellId::new("T", "a", "c1"),
        ValueLiteral::String("txt".into()),
    );
    assert!(matches!(
        compiled_prop.recompute(&o_txt),
        Err(CompilerError::Eval(EvalError::Type {
            ref cell,
            source: TypeError::InvalidOperandType {
                expected: ValueType::Number,
                found: ValueType::Text,
                ..
            },
        })) if **cell == CellId::new("T", "c", "c1")
    ));

    // With b pinned to 5.0, overriding a="txt" succeeds because b is a pinned literal barrier
    let mut o_pin_b = IndexMap::new();
    o_pin_b.insert(CellId::new("T", "b", "c1"), ValueLiteral::Number(5.0));
    let r_pin_b = compiled_prop.recompute(&o_pin_b).expect("pin b");
    let r_pin_then_txt = r_pin_b
        .recompute(&o_txt)
        .expect("pinned b shields downstream Stage A");
    let mut eff_pin_txt = o_pin_b;
    eff_pin_txt.extend(o_txt);
    assert_full_parity(
        &r_pin_then_txt,
        &manifest,
        &prop_tables,
        &eff_pin_txt,
        FunctionRegistry::standard_ref(),
    );
}

#[test]
fn test_scenario_7_rust_core_validation_errors() {
    let manifest = manifest_single_sheet("S1", &["T"]);
    let table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![RowSpec::new("r1").with_cell("c1", CellInput::number(1.0))],
    );
    let compiled = Arc::new(Compiler::compile(&manifest, &[table]).expect("compile"));

    // Unknown cell -> InspectionError::CellNotFound
    let mut o_missing = IndexMap::new();
    o_missing.insert(CellId::new("T", "missing", "c1"), ValueLiteral::Number(5.0));
    assert!(matches!(
        compiled.recompute(&o_missing),
        Err(CompilerError::Inspection(InspectionError::CellNotFound(cid)))
            if cid == CellId::new("T", "missing", "c1")
    ));

    // Non-finite floats -> ModelError::NonFiniteCellNumber
    for non_finite in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut o_nf = IndexMap::new();
        o_nf.insert(
            CellId::new("T", "r1", "c1"),
            ValueLiteral::Number(non_finite),
        );
        assert!(matches!(
            compiled.recompute(&o_nf),
            Err(CompilerError::Model(ModelError::NonFiniteCellNumber {
                table,
                row,
                column,
                ..
            })) if table == TableId::from("T")
                && row == RowId::from("r1")
                && column == ColId::from("c1")
        ));
    }

    // RecomputedModel::parse_coordinate supports 3-arg and IR string, rejects malformed
    let recomputed = compiled.recompute(&IndexMap::new()).expect("empty");
    assert_eq!(
        recomputed
            .parse_coordinate("T", Some("r1"), Some("c1"))
            .unwrap(),
        CellId::new("T", "r1", "c1")
    );
    assert_eq!(
        recomputed
            .parse_coordinate("T[\"r1\", \"c1\"]", None, None)
            .unwrap(),
        CellId::new("T", "r1", "c1")
    );
    assert!(matches!(
        recomputed.parse_coordinate("bad_coord", None, None),
        Err(InspectionError::InvalidCoordinate(_))
    ));
}

#[derive(Debug)]
struct TripleFunction;

impl ExcelFunction for TripleFunction {
    fn name(&self) -> &'static str {
        "TRIPLE"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Math
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        const PARAMS: &[ParameterDef] = &[ParameterDef::required(
            "x",
            "input value",
            ParamKind::Scalar,
            ParamType::Number,
        )];
        PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let Some(FunctionArg::Scalar(val)) = args.first() else {
            return Err(FunctionError::EvaluationFailure {
                function: "TRIPLE",
                message: "missing scalar argument".into(),
            });
        };
        match val.strict_number() {
            Ok(n) => Ok(CellValue::number(n * 3.0)),
            Err(e) => Ok(CellValue::Error(e)),
        }
    }
}

#[test]
fn test_scenario_8_formatting_parity_and_custom_registry() {
    let mut registry = FunctionRegistry::standard();
    registry.register(Arc::new(TripleFunction));

    let manifest = manifest_single_sheet("S1", &["Fin"]);
    let table = make_table(
        "Fin",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("rev")
                .with_format(Some(FormatPreset::Currency))
                .with_decimals(Some(1))
                .with_currency(Some(CurrencyCode::Usd))
                .with_cell("c1", CellInput::number(100.0)),
            RowSpec::new("tripled")
                .with_format(Some(FormatPreset::Currency))
                .with_decimals(Some(1))
                .with_currency(Some(CurrencyCode::Usd))
                .with_expr("TRIPLE(Fin[\"rev\", @col])"),
            RowSpec::new("margin")
                .with_format(Some(FormatPreset::Percentage))
                .with_decimals(Some(1))
                .with_expr("Fin[\"rev\", @col] / Fin[\"tripled\", @col]"),
        ],
    );
    let tables = vec![table];

    let compiled = Arc::new(
        Compiler::compile_with_registry(&manifest, &tables, &registry)
            .expect("compile with custom registry"),
    );

    let mut o1 = IndexMap::new();
    o1.insert(CellId::new("Fin", "rev", "c1"), ValueLiteral::Number(-50.0));
    let r1 = compiled
        .recompute_with_registry(&o1, &registry)
        .expect("recompute with custom registry");

    assert_eq!(
        r1.cell_value(
            &TableId::from("Fin"),
            &RowId::from("tripled"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(-150.0)
    );
    assert_eq!(
        r1.cell_formatted(
            &TableId::from("Fin"),
            &RowId::from("tripled"),
            &ColId::from("c1")
        )
        .unwrap(),
        "($150.0)"
    );
    assert_eq!(
        r1.cell_formatted_with_unit(
            &TableId::from("Fin"),
            &RowId::from("tripled"),
            &ColId::from("c1"),
            Some("M"),
        )
        .unwrap(),
        "($150.0M)"
    );
    assert_full_parity(&r1, &manifest, &tables, &o1, &registry);

    // Chained recompute_with_registry also resolves custom function
    let mut o2 = IndexMap::new();
    o2.insert(CellId::new("Fin", "rev", "c1"), ValueLiteral::Number(25.0));
    let r2 = r1
        .recompute_with_registry(&o2, &registry)
        .expect("chained recompute_with_registry");
    assert_eq!(
        r2.cell_value(
            &TableId::from("Fin"),
            &RowId::from("tripled"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(75.0)
    );
    assert_full_parity(&r2, &manifest, &tables, &o2, &registry);
}

#[test]
fn test_scenario_9_persisted_error_cell_types_and_formula_none_shadowing() {
    let manifest = manifest_single_sheet("S1", &["T"]);

    // 9a. Persisted static Some(Number) on runtime CellValue::Error(Div0) must catch Stage A conflicts.
    // If recompute inferred types from runtime CellValue::value_type(), Error(Div0) would look like None
    // and wrongly allow IF(TRUE, ratio, "hello").
    let err_type_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("d").with_cell("c1", CellInput::number(0.0)),
            RowSpec::new("ratio").with_expr("10 / T[\"d\", @col]"),
            RowSpec::new("x").with_cell("c1", CellInput::null()),
            RowSpec::new("pick").with_expr("IF(TRUE, T[\"ratio\", @col], T[\"x\", @col])"),
        ],
    );
    let err_tables = vec![err_type_table];
    let compiled_err = Arc::new(Compiler::compile(&manifest, &err_tables).expect("compile 9a"));
    assert_eq!(
        compiled_err
            .evaluated
            .get_cell(&CellId::new("T", "ratio", "c1")),
        Some(&CellValue::Error(ExcelError::Div0))
    );
    assert_eq!(
        compiled_err
            .evaluated
            .get_cell_type(&CellId::new("T", "ratio", "c1")),
        Some(ValueType::Number)
    );

    let mut o_bad_x = IndexMap::new();
    o_bad_x.insert(
        CellId::new("T", "x", "c1"),
        ValueLiteral::String("hello".into()),
    );
    assert!(matches!(
        compiled_err.recompute(&o_bad_x),
        Err(CompilerError::Eval(EvalError::Type {
            ref cell,
            source: TypeError::IncompatibleBranchTypes {
                function: "IF",
                expected: ValueType::Number,
                found: ValueType::Text,
                ..
            },
        })) if **cell == CellId::new("T", "pick", "c1")
    ));

    // Overriding x to a compatible number succeeds with full parity
    let mut o_num_x = IndexMap::new();
    o_num_x.insert(CellId::new("T", "x", "c1"), ValueLiteral::Number(5.0));
    let r_num_x = compiled_err.recompute(&o_num_x).expect("compatible x");
    assert_full_parity(
        &r_num_x,
        &manifest,
        &err_tables,
        &o_num_x,
        FunctionRegistry::standard_ref(),
    );

    // Pinning the error-producing formula cell directly to Text while x=5.0 fails Stage A at pick
    let mut o_ratio_txt = IndexMap::new();
    o_ratio_txt.insert(
        CellId::new("T", "ratio", "c1"),
        ValueLiteral::String("bad".into()),
    );
    assert!(matches!(
        r_num_x.recompute(&o_ratio_txt),
        Err(CompilerError::Eval(EvalError::Type {
            ref cell,
            source: TypeError::IncompatibleBranchTypes {
                function: "IF",
                expected: ValueType::Text,
                found: ValueType::Number,
                ..
            },
        })) if **cell == CellId::new("T", "pick", "c1")
    ));

    // 9b. Formula-node Some(Number) -> None shadowing in next_cell_types:
    // Base: a=10 (Some(Number)), b=IF(TRUE, NA(), a) (Error(Na), static Some(Number)),
    // c=20 (Some(Number)), d=IF(FALSE, b, c) (20.0, static Some(Number)).
    // Overriding { a: Null, c: "hello" } re-synthesizes formula b to None (shadowing base Some(Number)),
    // allowing d = IF(FALSE, None, Some(Text)) to unify to Some(Text) == "hello".
    let formula_shadow_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("b").with_expr("IF(TRUE, NA(), T[\"a\", @col])"),
            RowSpec::new("c").with_cell("c1", CellInput::number(20.0)),
            RowSpec::new("d").with_expr("IF(FALSE, T[\"b\", @col], T[\"c\", @col])"),
        ],
    );
    let formula_shadow_tables = vec![formula_shadow_table];
    let compiled_fshadow =
        Arc::new(Compiler::compile(&manifest, &formula_shadow_tables).expect("compile 9b"));
    assert_eq!(
        compiled_fshadow
            .evaluated
            .get_cell_type(&CellId::new("T", "b", "c1")),
        Some(ValueType::Number)
    );

    let mut o_fshadow = IndexMap::new();
    o_fshadow.insert(CellId::new("T", "a", "c1"), ValueLiteral::Null);
    o_fshadow.insert(
        CellId::new("T", "c", "c1"),
        ValueLiteral::String("hello".into()),
    );
    let r_fshadow = compiled_fshadow
        .recompute(&o_fshadow)
        .expect("formula b shadows base Some(Number) with None");
    assert_eq!(
        r_fshadow
            .cell_value(&TableId::from("T"), &RowId::from("d"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Text("hello".into())
    );
    assert_full_parity(
        &r_fshadow,
        &manifest,
        &formula_shadow_tables,
        &o_fshadow,
        FunctionRegistry::standard_ref(),
    );

    // Chaining a=99.0 re-synthesizes b: Some(Number), which now conflicts with c: Some(Text) at d
    let mut o_reconflict = IndexMap::new();
    o_reconflict.insert(CellId::new("T", "a", "c1"), ValueLiteral::Number(99.0));
    assert!(matches!(
        r_fshadow.recompute(&o_reconflict),
        Err(CompilerError::Eval(EvalError::Type {
            ref cell,
            source: TypeError::IncompatibleBranchTypes {
                function: "IF",
                expected: ValueType::Number,
                found: ValueType::Text,
                ..
            },
        })) if **cell == CellId::new("T", "d", "c1")
    ));

    // 9c. Base NA() cell (static None, runtime Error(Na)) overridden to Text vs Number
    let na_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("na_cell").with_expr("NA()"),
            RowSpec::new("guard").with_expr("IF(TRUE, 1, T[\"na_cell\", @col])"),
        ],
    );
    let na_tables = vec![na_table];
    let compiled_na = Arc::new(Compiler::compile(&manifest, &na_tables).expect("compile 9c"));
    assert_eq!(
        compiled_na
            .evaluated
            .get_cell_type(&CellId::new("T", "na_cell", "c1")),
        None
    );

    let mut o_na_txt = IndexMap::new();
    o_na_txt.insert(
        CellId::new("T", "na_cell", "c1"),
        ValueLiteral::String("bad".into()),
    );
    assert!(matches!(
        compiled_na.recompute(&o_na_txt),
        Err(CompilerError::Eval(EvalError::Type {
            ref cell,
            source: TypeError::IncompatibleBranchTypes {
                function: "IF",
                expected: ValueType::Number,
                found: ValueType::Text,
                ..
            },
        })) if **cell == CellId::new("T", "guard", "c1")
    ));

    let mut o_na_num = IndexMap::new();
    o_na_num.insert(
        CellId::new("T", "na_cell", "c1"),
        ValueLiteral::Number(42.0),
    );
    let r_na_num = compiled_na
        .recompute(&o_na_num)
        .expect("NA() pinned to number");
    assert!(r_na_num.errors().is_empty());
    assert_full_parity(
        &r_na_num,
        &manifest,
        &na_tables,
        &o_na_num,
        FunctionRegistry::standard_ref(),
    );
}

#[derive(Debug)]
struct CountingProbeFunction {
    stage_a_calls: Arc<AtomicUsize>,
    stage_b_calls: Arc<AtomicUsize>,
}

impl ExcelFunction for CountingProbeFunction {
    fn name(&self) -> &'static str {
        "PROBE"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Math
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        const PARAMS: &[ParameterDef] = &[ParameterDef::required(
            "x",
            "input value",
            ParamKind::Scalar,
            ParamType::Any,
        )];
        PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        // Invoked exclusively by Stage A (`validate_and_synth_expr`), never during Stage B evaluation.
        self.stage_a_calls.fetch_add(1, Ordering::SeqCst);
        None
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        self.stage_b_calls.fetch_add(1, Ordering::SeqCst);
        let Some(FunctionArg::Scalar(val)) = args.first() else {
            return Err(FunctionError::EvaluationFailure {
                function: "PROBE",
                message: "missing scalar argument".into(),
            });
        };
        Ok((*val).clone())
    }
}

#[test]
fn test_scenario_10_incremental_eval_count_and_stage_a_bypass() {
    let stage_a_calls = Arc::new(AtomicUsize::new(0));
    let stage_b_calls = Arc::new(AtomicUsize::new(0));

    let mut registry = FunctionRegistry::standard();
    registry.register(Arc::new(CountingProbeFunction {
        stage_a_calls: Arc::clone(&stage_a_calls),
        stage_b_calls: Arc::clone(&stage_b_calls),
    }));

    // Two disjoint 2-hop chains:
    //   Branch A: a0 -> a1 = PROBE(a0) -> a2 = PROBE(a1)
    //   Branch B: b0 -> b1 = PROBE(b0) -> b2 = PROBE(b1)
    let manifest = manifest_single_sheet("S1", &["P"]);
    let table = make_table(
        "P",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a0").with_cell("c1", CellInput::number(1.0)),
            RowSpec::new("a1").with_expr("PROBE(P[\"a0\", @col])"),
            RowSpec::new("a2").with_expr("PROBE(P[\"a1\", @col])"),
            RowSpec::new("b0").with_cell("c1", CellInput::number(2.0)),
            RowSpec::new("b1").with_expr("PROBE(P[\"b0\", @col])"),
            RowSpec::new("b2").with_expr("PROBE(P[\"b1\", @col])"),
        ],
    );
    let tables = vec![table];

    let compiled = Arc::new(
        Compiler::compile_with_registry(&manifest, &tables, &registry)
            .expect("compile with probe registry"),
    );
    assert_eq!(stage_a_calls.swap(0, Ordering::SeqCst), 4);
    assert_eq!(stage_b_calls.swap(0, Ordering::SeqCst), 4);

    // 1. Same-type override on Branch A: bypasses Stage A completely (0), evaluates only Branch A (2)
    let mut o_same_type = IndexMap::new();
    o_same_type.insert(CellId::new("P", "a0", "c1"), ValueLiteral::Number(10.0));
    let r_same = compiled
        .recompute_with_registry(&o_same_type, &registry)
        .expect("same-type recompute");
    assert_eq!(stage_a_calls.swap(0, Ordering::SeqCst), 0);
    assert_eq!(stage_b_calls.swap(0, Ordering::SeqCst), 2);
    assert_eq!(
        r_same
            .cell_value(&TableId::from("P"), &RowId::from("a2"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(10.0)
    );

    // 2. No-op override (same value, same type): 0 Stage A and 0 Stage B evaluations
    let r_noop = r_same
        .recompute_with_registry(&o_same_type, &registry)
        .expect("noop recompute");
    assert_eq!(stage_a_calls.swap(0, Ordering::SeqCst), 0);
    assert_eq!(stage_b_calls.swap(0, Ordering::SeqCst), 0);
    assert_eq!(
        r_noop
            .cell_value(&TableId::from("P"), &RowId::from("a2"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(10.0)
    );

    // 3. Pin barrier at a1:
    //    - Base a1 = PROBE(a0) has synthesized static type None, so pinning a1=50.0 transitions
    //      None -> Some(Number): runs Stage A and Stage B ONLY on a2 (1 call each, never Branch B).
    let mut o_pin_a1 = IndexMap::new();
    o_pin_a1.insert(CellId::new("P", "a1", "c1"), ValueLiteral::Number(50.0));
    let r_pinned = compiled
        .recompute_with_registry(&o_pin_a1, &registry)
        .expect("pin a1");
    assert_eq!(stage_a_calls.swap(0, Ordering::SeqCst), 1);
    assert_eq!(stage_b_calls.swap(0, Ordering::SeqCst), 1);

    //    - Re-pinning a1=60.0 is same-type (Some(Number) -> Some(Number)): bypasses Stage A (0), runs only a2 (1).
    let mut o_repin_a1 = IndexMap::new();
    o_repin_a1.insert(CellId::new("P", "a1", "c1"), ValueLiteral::Number(60.0));
    let r_repinned = r_pinned
        .recompute_with_registry(&o_repin_a1, &registry)
        .expect("re-pin a1 same type");
    assert_eq!(stage_a_calls.swap(0, Ordering::SeqCst), 0);
    assert_eq!(stage_b_calls.swap(0, Ordering::SeqCst), 1);
    assert_eq!(
        r_repinned
            .cell_value(&TableId::from("P"), &RowId::from("a2"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(60.0)
    );

    //    - Changing a0 (same-type OR type-changing) behind pinned a1 performs 0 Stage A and 0 Stage B calls.
    let mut o_blocked_a0 = IndexMap::new();
    o_blocked_a0.insert(CellId::new("P", "a0", "c1"), ValueLiteral::Number(99.0));
    let r_blocked = r_pinned
        .recompute_with_registry(&o_blocked_a0, &registry)
        .expect("a0 blocked by pinned a1");
    assert_eq!(stage_a_calls.swap(0, Ordering::SeqCst), 0);
    assert_eq!(stage_b_calls.swap(0, Ordering::SeqCst), 0);
    assert_eq!(
        r_blocked
            .cell_value(&TableId::from("P"), &RowId::from("a2"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(50.0)
    );

    let mut o_blocked_type = IndexMap::new();
    o_blocked_type.insert(
        CellId::new("P", "a0", "c1"),
        ValueLiteral::String("blocked".into()),
    );
    let r_blocked_type = r_pinned
        .recompute_with_registry(&o_blocked_type, &registry)
        .expect("type-changing a0 blocked by pinned a1");
    assert_eq!(stage_a_calls.swap(0, Ordering::SeqCst), 0);
    assert_eq!(stage_b_calls.swap(0, Ordering::SeqCst), 0);
    assert_eq!(
        r_blocked_type
            .cell_value(&TableId::from("P"), &RowId::from("a2"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(50.0)
    );

    // 4. Type-changing override on Branch A (Number -> Text): runs Stage A and Stage B ONLY on Branch A (2 each)
    let mut o_type_change = IndexMap::new();
    o_type_change.insert(
        CellId::new("P", "a0", "c1"),
        ValueLiteral::String("hello".into()),
    );
    let r_typed = compiled
        .recompute_with_registry(&o_type_change, &registry)
        .expect("type-changing recompute");
    assert_eq!(stage_a_calls.swap(0, Ordering::SeqCst), 2);
    assert_eq!(stage_b_calls.swap(0, Ordering::SeqCst), 2);
    assert_eq!(
        r_typed
            .cell_value(&TableId::from("P"), &RowId::from("a2"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Text("hello".into())
    );
    assert_eq!(
        r_typed
            .cell_value(&TableId::from("P"), &RowId::from("b2"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(2.0)
    );
}

#[test]
fn test_scenario_11_multi_seed_ancestor_descendant_and_simultaneous_pin_type_change() {
    let manifest = manifest_single_sheet("S1", &["G"]);

    // 11a. Diamond + chain: a -> b -> c -> d, a -> e -> d
    let graph_table = make_table(
        "G",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(2.0)),
            RowSpec::new("b").with_expr("G[\"a\", @col] * 2"),
            RowSpec::new("c").with_expr("G[\"b\", @col] + 10"),
            RowSpec::new("e").with_expr("G[\"a\", @col] * 3"),
            RowSpec::new("d").with_expr("G[\"c\", @col] + G[\"e\", @col]"),
        ],
    );
    let graph_tables = vec![graph_table];
    let compiled_g = Arc::new(Compiler::compile(&manifest, &graph_tables).expect("compile 11a"));

    // Simultaneous ancestor (a) and intermediate descendant (c) value-changing overrides
    let mut o_ac = IndexMap::new();
    o_ac.insert(CellId::new("G", "a", "c1"), ValueLiteral::Number(100.0));
    o_ac.insert(CellId::new("G", "c", "c1"), ValueLiteral::Number(999.0));
    let r_ac = compiled_g.recompute(&o_ac).expect("recompute a+c");
    assert_eq!(
        r_ac.cell_value(&TableId::from("G"), &RowId::from("b"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(200.0)
    );
    assert_eq!(
        r_ac.cell_value(&TableId::from("G"), &RowId::from("c"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(999.0)
    );
    assert_eq!(
        r_ac.cell_value(&TableId::from("G"), &RowId::from("e"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(300.0)
    );
    assert_eq!(
        r_ac.cell_value(&TableId::from("G"), &RowId::from("d"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(1299.0)
    );
    assert_full_parity(
        &r_ac,
        &manifest,
        &graph_tables,
        &o_ac,
        FunctionRegistry::standard_ref(),
    );

    // Simultaneous ancestor (a) and direct child (b) value-changing overrides
    let mut o_ab = IndexMap::new();
    o_ab.insert(CellId::new("G", "a", "c1"), ValueLiteral::Number(100.0));
    o_ab.insert(CellId::new("G", "b", "c1"), ValueLiteral::Number(50.0));
    let r_ab = compiled_g.recompute(&o_ab).expect("recompute a+b");
    assert_eq!(
        r_ab.cell_value(&TableId::from("G"), &RowId::from("c"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(60.0)
    );
    assert_eq!(
        r_ab.cell_value(&TableId::from("G"), &RowId::from("d"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(360.0)
    );
    assert_full_parity(
        &r_ab,
        &manifest,
        &graph_tables,
        &o_ab,
        FunctionRegistry::standard_ref(),
    );

    // 11b. Single-call simultaneous upstream type change + downstream pin barrier (both map orders)
    let barrier_table = make_table(
        "G",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("b").with_expr("IF(TRUE, G[\"a\", @col], G[\"a\", @col])"),
            RowSpec::new("c").with_expr("G[\"b\", @col] + 1"),
        ],
    );
    let barrier_tables = vec![barrier_table];
    let compiled_bar =
        Arc::new(Compiler::compile(&manifest, &barrier_tables).expect("compile 11b"));

    let mut o_order1 = IndexMap::new();
    o_order1.insert(
        CellId::new("G", "a", "c1"),
        ValueLiteral::String("txt".into()),
    );
    o_order1.insert(CellId::new("G", "b", "c1"), ValueLiteral::Number(5.0));
    let r_order1 = compiled_bar
        .recompute(&o_order1)
        .expect("single-call type change + downstream pin (a then b)");
    assert_full_parity(
        &r_order1,
        &manifest,
        &barrier_tables,
        &o_order1,
        FunctionRegistry::standard_ref(),
    );

    let mut o_order2 = IndexMap::new();
    o_order2.insert(CellId::new("G", "b", "c1"), ValueLiteral::Number(5.0));
    o_order2.insert(
        CellId::new("G", "a", "c1"),
        ValueLiteral::String("txt".into()),
    );
    let r_order2 = compiled_bar
        .recompute(&o_order2)
        .expect("single-call type change + downstream pin (b then a)");
    assert_full_parity(
        &r_order2,
        &manifest,
        &barrier_tables,
        &o_order2,
        FunctionRegistry::standard_ref(),
    );

    // 11c. Multi-period col.prev(1) cascade (y1 -> y2 -> y3 -> y4) with mid-chain pin barrier at y2
    let temporal_table = make_table(
        "G",
        vec![
            ColumnSpec::new("y1"),
            ColumnSpec::new("y2"),
            ColumnSpec::new("y3"),
            ColumnSpec::new("y4"),
        ],
        vec![
            RowSpec::new("rev")
                .with_cell("y1", CellInput::number(100.0))
                .with_cell("y2", CellInput::formula("G[\"rev\", col.prev(1)] * 2"))
                .with_cell("y3", CellInput::formula("G[\"rev\", col.prev(1)] * 2"))
                .with_cell("y4", CellInput::formula("G[\"rev\", col.prev(1)] * 2")),
        ],
    );
    let temporal_tables = vec![temporal_table];
    let compiled_tmp =
        Arc::new(Compiler::compile(&manifest, &temporal_tables).expect("compile 11c"));

    let mut o_pin_y2 = IndexMap::new();
    o_pin_y2.insert(CellId::new("G", "rev", "y2"), ValueLiteral::Number(500.0));
    let r_pin_y2 = compiled_tmp.recompute(&o_pin_y2).expect("pin y2");

    let mut o_chg_y1 = IndexMap::new();
    o_chg_y1.insert(CellId::new("G", "rev", "y1"), ValueLiteral::Number(999.0));
    let r_chg_y1 = r_pin_y2
        .recompute(&o_chg_y1)
        .expect("y1 blocked from y2..y4");
    assert_eq!(
        r_chg_y1
            .cell_value(&TableId::from("G"), &RowId::from("rev"), &ColId::from("y4"))
            .unwrap(),
        CellValue::Number(2000.0)
    );
    let mut eff_tmp = o_pin_y2;
    eff_tmp.extend(o_chg_y1);
    assert_full_parity(
        &r_chg_y1,
        &manifest,
        &temporal_tables,
        &eff_tmp,
        FunctionRegistry::standard_ref(),
    );
}

#[test]
fn test_scenario_12_lookup_descriptor_relational_iferror_empty_and_forbid_slice() {
    // 12a. XLOOKUP, INDEX, descriptor-column overrides, slice homogeneity, and AllowInSlice vs selected Null
    let manifest_lookup = manifest_single_sheet("S1", &["Catalog", "Query"]);
    let catalog = make_table(
        "Catalog",
        vec![
            ColumnSpec::descriptor("code", "Code"),
            ColumnSpec::new("price"),
        ],
        vec![
            RowSpec::new("r1")
                .with_cell("code", CellInput::string("A"))
                .with_cell("price", CellInput::number(10.0)),
            RowSpec::new("r2")
                .with_cell("code", CellInput::string("B"))
                .with_cell("price", CellInput::number(20.0)),
            RowSpec::new("r3")
                .with_cell("code", CellInput::string("C"))
                .with_cell("price", CellInput::null()),
        ],
    );
    let query = make_table(
        "Query",
        vec![ColumnSpec::new("val")],
        vec![
            RowSpec::new("key").with_cell("val", CellInput::string("A")),
            RowSpec::new("idx").with_cell("val", CellInput::number(1.0)),
            RowSpec::new("looked_up").with_expr(
                "XLOOKUP(Query[\"key\", @col], Catalog[\"r1\"..\"r3\", \"code\"], Catalog[\"r1\"..\"r3\", \"price\"], 0)",
            ),
            RowSpec::new("indexed")
                .with_expr("INDEX(Catalog[\"r1\"..\"r3\", \"price\"], Query[\"idx\", @col])"),
        ],
    );
    let lookup_tables = vec![catalog, query];
    let compiled_lookup =
        Arc::new(Compiler::compile(&manifest_lookup, &lookup_tables).expect("compile 12a"));

    // Overriding descriptor cell referenced by XLOOKUP
    let mut o_desc = IndexMap::new();
    o_desc.insert(
        CellId::new("Catalog", "r2", "code"),
        ValueLiteral::String("Z".into()),
    );
    o_desc.insert(
        CellId::new("Query", "key", "val"),
        ValueLiteral::String("Z".into()),
    );
    let r_desc = compiled_lookup
        .recompute(&o_desc)
        .expect("descriptor override feeds XLOOKUP");
    assert_eq!(
        r_desc
            .cell_value(
                &TableId::from("Query"),
                &RowId::from("looked_up"),
                &ColId::from("val")
            )
            .unwrap(),
        CellValue::Number(20.0)
    );
    assert_full_parity(
        &r_desc,
        &manifest_lookup,
        &lookup_tables,
        &o_desc,
        FunctionRegistry::standard_ref(),
    );

    // XLOOKUP fallback when unmatched
    let mut o_miss = IndexMap::new();
    o_miss.insert(
        CellId::new("Query", "key", "val"),
        ValueLiteral::String("MISSING".into()),
    );
    let r_miss = compiled_lookup.recompute(&o_miss).expect("miss fallback");
    assert_eq!(
        r_miss
            .cell_value(
                &TableId::from("Query"),
                &RowId::from("looked_up"),
                &ColId::from("val")
            )
            .unwrap(),
        CellValue::Number(0.0)
    );

    // Selecting Null cell via XLOOKUP or INDEX fails Stage B with EmptyArgument
    let mut o_sel_null = IndexMap::new();
    o_sel_null.insert(
        CellId::new("Query", "key", "val"),
        ValueLiteral::String("C".into()),
    );
    assert!(matches!(
        compiled_lookup.recompute(&o_sel_null),
        Err(CompilerError::Eval(EvalError::Type {
            source: TypeError::EmptyArgument {
                function: "XLOOKUP",
                ..
            },
            ..
        }))
    ));

    let mut o_idx_null = IndexMap::new();
    o_idx_null.insert(
        CellId::new("Query", "idx", "val"),
        ValueLiteral::Number(3.0),
    );
    assert!(matches!(
        compiled_lookup.recompute(&o_idx_null),
        Err(CompilerError::Eval(EvalError::Type {
            source: TypeError::EmptyArgument {
                function: "INDEX",
                ..
            },
            ..
        }))
    ));

    // Out-of-bounds INDEX produces #REF! in errors()
    let mut o_idx_oob = IndexMap::new();
    o_idx_oob.insert(
        CellId::new("Query", "idx", "val"),
        ValueLiteral::Number(99.0),
    );
    let r_oob = compiled_lookup
        .recompute(&o_idx_oob)
        .expect("INDEX #REF! is domain error");
    assert_eq!(r_oob.errors().len(), 1);
    assert_eq!(r_oob.errors()[0].error, ExcelError::Ref);
    assert_full_parity(
        &r_oob,
        &manifest_lookup,
        &lookup_tables,
        &o_idx_oob,
        FunctionRegistry::standard_ref(),
    );

    // Violating return_array homogeneity even on unselected row r3 fails Stage A
    let mut o_het_ret = IndexMap::new();
    o_het_ret.insert(
        CellId::new("Catalog", "r3", "price"),
        ValueLiteral::String("bad".into()),
    );
    assert!(matches!(
        compiled_lookup.recompute(&o_het_ret),
        Err(CompilerError::Eval(EvalError::Type {
            source: TypeError::InvalidArgumentType {
                function: "XLOOKUP",
                param: "return_array",
                expected: ValueType::Number,
                found: ValueType::Text,
                ..
            },
            ..
        }))
    ));

    // Violating lookup_array homogeneity fails Stage A
    let mut o_het_lookup = IndexMap::new();
    o_het_lookup.insert(
        CellId::new("Catalog", "r1", "code"),
        ValueLiteral::Number(123.0),
    );
    assert!(matches!(
        compiled_lookup.recompute(&o_het_lookup),
        Err(CompilerError::Eval(EvalError::Type {
            source: TypeError::InvalidArgumentType {
                function: "XLOOKUP",
                param: "lookup_array",
                expected: ValueType::Text,
                found: ValueType::Number,
                ..
            },
            ..
        }))
    ));

    // 12b. Top-level direct reference formula evaluating to Empty fails Stage B with EmptyFormulaResult
    let manifest_single = manifest_single_sheet("S1", &["T"]);
    let empty_root_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("direct").with_expr("T[\"a\", @col]"),
        ],
    );
    let compiled_er =
        Arc::new(Compiler::compile(&manifest_single, &[empty_root_table]).expect("compile 12b"));
    let mut o_er = IndexMap::new();
    o_er.insert(CellId::new("T", "a", "c1"), ValueLiteral::Null);
    assert!(matches!(
        compiled_er.recompute(&o_er),
        Err(CompilerError::Eval(EvalError::Type {
            ref cell,
            source: TypeError::EmptyFormulaResult,
        })) if **cell == CellId::new("T", "direct", "c1")
    ));

    // 12c. IFERROR, ISERROR, CHOOSE, dormant fallback validation, and same-cell error variant transitions
    let trap_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("denom").with_cell("c1", CellInput::number(2.0)),
            RowSpec::new("fallback").with_cell("c1", CellInput::number(0.0)),
            RowSpec::new("flag").with_cell("c1", CellInput::boolean(true)),
            RowSpec::new("neg").with_cell("c1", CellInput::number(1.0)),
            RowSpec::new("choice_idx").with_cell("c1", CellInput::number(1.0)),
            RowSpec::new("v1").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("v2").with_cell("c1", CellInput::number(20.0)),
            RowSpec::new("ratio").with_expr("10 / T[\"denom\", @col]"),
            RowSpec::new("safe").with_expr("IFERROR(T[\"ratio\", @col], T[\"fallback\", @col])"),
            RowSpec::new("is_err").with_expr("ISERROR(T[\"ratio\", @col])"),
            RowSpec::new("alt")
                .with_expr("IF(T[\"flag\", @col], 10 / T[\"denom\", @col], LN(T[\"neg\", @col]))"),
            RowSpec::new("chosen")
                .with_expr("CHOOSE(T[\"choice_idx\", @col], T[\"v1\", @col], T[\"v2\", @col])"),
        ],
    );
    let trap_tables = vec![trap_table];
    let compiled_trap =
        Arc::new(Compiler::compile(&manifest_single, &trap_tables).expect("compile 12c"));

    // denom=0 triggers #DIV/0! in ratio and alt, trapped cleanly by safe, detected by is_err
    let mut o_div0 = IndexMap::new();
    o_div0.insert(CellId::new("T", "denom", "c1"), ValueLiteral::Number(0.0));
    let r_div0 = compiled_trap.recompute(&o_div0).expect("div0 trapped");
    assert_eq!(
        r_div0
            .cell_value(
                &TableId::from("T"),
                &RowId::from("safe"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Number(0.0)
    );
    assert_eq!(
        r_div0
            .cell_value(
                &TableId::from("T"),
                &RowId::from("is_err"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Boolean(true)
    );
    assert_eq!(
        r_div0
            .errors()
            .iter()
            .map(|e| (e.coordinate.clone(), e.error))
            .collect::<Vec<_>>(),
        vec![
            (CellId::new("T", "ratio", "c1"), ExcelError::Div0),
            (CellId::new("T", "alt", "c1"), ExcelError::Div0),
        ]
    );
    assert_full_parity(
        &r_div0,
        &manifest_single,
        &trap_tables,
        &o_div0,
        FunctionRegistry::standard_ref(),
    );

    // Chaining flag=false and neg=-1 switches alt from #DIV/0! to #NUM! on the same cell
    let mut o_num_alt = IndexMap::new();
    o_num_alt.insert(CellId::new("T", "flag", "c1"), ValueLiteral::Boolean(false));
    o_num_alt.insert(CellId::new("T", "neg", "c1"), ValueLiteral::Number(-1.0));
    let r_num_alt = r_div0.recompute(&o_num_alt).expect("alt switches to #NUM!");
    assert_eq!(
        r_num_alt
            .cell_value(&TableId::from("T"), &RowId::from("alt"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Error(ExcelError::Num)
    );
    let mut eff_alt = o_div0.clone();
    eff_alt.extend(o_num_alt);
    assert_full_parity(
        &r_num_alt,
        &manifest_single,
        &trap_tables,
        &eff_alt,
        FunctionRegistry::standard_ref(),
    );

    // Activating dormant Null fallback in IFERROR fails Stage B with EmptyArgument
    let mut o_null_fb = IndexMap::new();
    o_null_fb.insert(CellId::new("T", "denom", "c1"), ValueLiteral::Number(0.0));
    o_null_fb.insert(CellId::new("T", "fallback", "c1"), ValueLiteral::Null);
    assert!(matches!(
        compiled_trap.recompute(&o_null_fb),
        Err(CompilerError::Eval(EvalError::Type {
            source: TypeError::EmptyArgument {
                function: "IFERROR",
                ..
            },
            ..
        }))
    ));

    // Dormant IFERROR fallback and dormant CHOOSE arm type violations are caught by Stage A
    let mut o_bad_fb = IndexMap::new();
    o_bad_fb.insert(
        CellId::new("T", "fallback", "c1"),
        ValueLiteral::String("bad".into()),
    );
    assert!(matches!(
        compiled_trap.recompute(&o_bad_fb),
        Err(CompilerError::Eval(EvalError::Type {
            source: TypeError::IncompatibleBranchTypes {
                function: "IFERROR",
                ..
            },
            ..
        }))
    ));

    let mut o_bad_choose = IndexMap::new();
    o_bad_choose.insert(
        CellId::new("T", "v2", "c1"),
        ValueLiteral::String("bad".into()),
    );
    assert!(matches!(
        compiled_trap.recompute(&o_bad_choose),
        Err(CompilerError::Eval(EvalError::Type {
            source: TypeError::IncompatibleBranchTypes {
                function: "CHOOSE",
                ..
            },
            ..
        }))
    ));

    // Out-of-bounds CHOOSE index yields #VALUE!
    let mut o_oob_choose = IndexMap::new();
    o_oob_choose.insert(
        CellId::new("T", "choice_idx", "c1"),
        ValueLiteral::Number(5.0),
    );
    let r_oob_choose = compiled_trap
        .recompute(&o_oob_choose)
        .expect("CHOOSE #VALUE!");
    assert_eq!(
        r_oob_choose
            .cell_value(
                &TableId::from("T"),
                &RowId::from("chosen"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Error(ExcelError::Value)
    );
    assert_full_parity(
        &r_oob_choose,
        &manifest_single,
        &trap_tables,
        &o_oob_choose,
        FunctionRegistry::standard_ref(),
    );

    // 12d. Relational comparisons: one-sided type change fails Stage A, symmetric Number -> Text passes
    let rel_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("b").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("eq").with_expr("T[\"a\", @col] = T[\"b\", @col]"),
        ],
    );
    let rel_tables = vec![rel_table];
    let compiled_rel =
        Arc::new(Compiler::compile(&manifest_single, &rel_tables).expect("compile 12d"));

    let mut o_one_side = IndexMap::new();
    o_one_side.insert(
        CellId::new("T", "a", "c1"),
        ValueLiteral::String("Hello".into()),
    );
    assert!(matches!(
        compiled_rel.recompute(&o_one_side),
        Err(CompilerError::Eval(EvalError::Type {
            source: TypeError::IncompatibleComparison {
                left: ValueType::Text,
                right: ValueType::Number,
                ..
            },
            ..
        }))
    ));

    let mut o_both_text = IndexMap::new();
    o_both_text.insert(
        CellId::new("T", "a", "c1"),
        ValueLiteral::String("Hello".into()),
    );
    o_both_text.insert(
        CellId::new("T", "b", "c1"),
        ValueLiteral::String("HELLO".into()),
    );
    let r_both_text = compiled_rel
        .recompute(&o_both_text)
        .expect("symmetric text comparison");
    assert_eq!(
        r_both_text
            .cell_value(&TableId::from("T"), &RowId::from("eq"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Boolean(true)
    );
    assert_full_parity(
        &r_both_text,
        &manifest_single,
        &rel_tables,
        &o_both_text,
        FunctionRegistry::standard_ref(),
    );

    // 12e. EmptyPolicy::Forbid slice (NPV): overriding a cash flow to Null must fail Stage B
    let npv_table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("rate").with_cell("c1", CellInput::number(0.1)),
            RowSpec::new("cf1").with_cell("c1", CellInput::number(100.0)),
            RowSpec::new("cf2").with_cell("c1", CellInput::number(200.0)),
            RowSpec::new("npv").with_expr("NPV(T[\"rate\", @col], T[\"cf1\"..\"cf2\", @col])"),
        ],
    );
    let npv_tables = vec![npv_table];
    let compiled_npv =
        Arc::new(Compiler::compile(&manifest_single, &npv_tables).expect("compile 12e"));

    let mut o_cf = IndexMap::new();
    o_cf.insert(CellId::new("T", "cf1", "c1"), ValueLiteral::Number(150.0));
    let r_cf = compiled_npv.recompute(&o_cf).expect("NPV update");
    assert_full_parity(
        &r_cf,
        &manifest_single,
        &npv_tables,
        &o_cf,
        FunctionRegistry::standard_ref(),
    );

    let mut o_cf_null = IndexMap::new();
    o_cf_null.insert(CellId::new("T", "cf1", "c1"), ValueLiteral::Null);
    assert!(matches!(
        compiled_npv.recompute(&o_cf_null),
        Err(CompilerError::Eval(EvalError::Type {
            source: TypeError::EmptyArgument {
                function: "NPV",
                ..
            },
            ..
        }))
    ));
}

#[test]
fn test_scenario_13_chaining_roundtrips_neg_zero_0d_format_special_coords_and_concurrency() {
    let manifest = manifest_single_sheet("S1", &["T"]);

    // 13a-d. Non-zero -> -0.0, chained empty overrides, same-cell type roundtrip, re-pinning formula to base value
    let table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(10.0)),
            RowSpec::new("b").with_expr("T[\"a\", @col] * 2"),
            RowSpec::new("x").with_cell("c1", CellInput::number(5.0)),
            RowSpec::new("y").with_cell("c1", CellInput::number(20.0)),
            RowSpec::new("tot").with_expr("SUM(T[\"x\"..\"y\", @col])"),
        ],
    );
    let tables = vec![table];
    let compiled = Arc::new(Compiler::compile(&manifest, &tables).expect("compile 13"));

    // 13a. Non-zero -> -0.0 enters next_values.insert and normalizes to +0.0 bits
    let mut o_neg0 = IndexMap::new();
    o_neg0.insert(CellId::new("T", "a", "c1"), ValueLiteral::Number(-0.0));
    let r_neg0 = compiled.recompute(&o_neg0).expect("10.0 -> -0.0");
    let CellValue::Number(a_zero) = r_neg0
        .cell_value(&TableId::from("T"), &RowId::from("a"), &ColId::from("c1"))
        .unwrap()
    else {
        panic!("expected Number(0.0)");
    };
    assert_eq!(a_zero.to_bits(), 0.0_f64.to_bits());
    assert_full_parity(
        &r_neg0,
        &manifest,
        &tables,
        &o_neg0,
        FunctionRegistry::standard_ref(),
    );

    // 13b & 13d. Pin formula b=50, re-pin b back to base evaluated value 20, chain empty {}, then change a=100:
    // b must stay pinned at 20 across both the base-value re-pin and the empty chained recompute.
    let mut o_b50 = IndexMap::new();
    o_b50.insert(CellId::new("T", "b", "c1"), ValueLiteral::Number(50.0));
    let r_b50 = compiled.recompute(&o_b50).expect("pin b=50");

    let mut o_b20 = IndexMap::new();
    o_b20.insert(CellId::new("T", "b", "c1"), ValueLiteral::Number(20.0));
    let r_b20 = r_b50.recompute(&o_b20).expect("re-pin b=20");
    let r_b20_empty = r_b20
        .recompute(&IndexMap::new())
        .expect("empty chained recompute preserves pins");

    let mut o_a100 = IndexMap::new();
    o_a100.insert(CellId::new("T", "a", "c1"), ValueLiteral::Number(100.0));
    let r_after = r_b20_empty.recompute(&o_a100).expect("change a=100");
    assert_eq!(
        r_after
            .cell_value(&TableId::from("T"), &RowId::from("b"), &ColId::from("c1"))
            .unwrap(),
        CellValue::Number(20.0)
    );
    let mut eff_b20 = o_b20;
    eff_b20.extend(o_a100);
    assert_full_parity(
        &r_after,
        &manifest,
        &tables,
        &eff_b20,
        FunctionRegistry::standard_ref(),
    );

    // 13c. Same-cell multi-step type roundtrip: Number(5) -> Null -> Number(15) -> Null -> Number(25)
    let mut o_x_null = IndexMap::new();
    o_x_null.insert(CellId::new("T", "x", "c1"), ValueLiteral::Null);
    let mut o_x_15 = IndexMap::new();
    o_x_15.insert(CellId::new("T", "x", "c1"), ValueLiteral::Number(15.0));
    let mut o_x_25 = IndexMap::new();
    o_x_25.insert(CellId::new("T", "x", "c1"), ValueLiteral::Number(25.0));

    let rt1 = compiled.recompute(&o_x_null).expect("rt1 Null");
    let rt2 = rt1.recompute(&o_x_15).expect("rt2 Number(15)");
    let rt3 = rt2.recompute(&o_x_null).expect("rt3 Null again");
    let rt4 = rt3.recompute(&o_x_25).expect("rt4 Number(25)");
    assert_full_parity(
        &rt1,
        &manifest,
        &tables,
        &o_x_null,
        FunctionRegistry::standard_ref(),
    );
    assert_full_parity(
        &rt2,
        &manifest,
        &tables,
        &o_x_15,
        FunctionRegistry::standard_ref(),
    );
    assert_full_parity(
        &rt3,
        &manifest,
        &tables,
        &o_x_null,
        FunctionRegistry::standard_ref(),
    );
    assert_full_parity(
        &rt4,
        &manifest,
        &tables,
        &o_x_25,
        FunctionRegistry::standard_ref(),
    );

    // 13e & 13f. 0D DetailedCellInput formatting preservation & special-character RowId/ColId coordinates
    let special_table = make_table(
        "T",
        vec![ColumnSpec::new("col 1")],
        vec![
            RowSpec::new("row\", \"y").with_cell(
                "col 1",
                CellInput::Detailed(DetailedCellInput {
                    value: Some(ValueLiteral::Number(100.0)),
                    format: Some(FormatPreset::Currency),
                    decimals: Some(2),
                    currency: Some(CurrencyCode::Eur),
                    ..Default::default()
                }),
            ),
            RowSpec::new("doubled").with_expr(r#"T["row\", \"y", "col 1"] * 2"#),
        ],
    );
    let special_tables = vec![special_table];
    let compiled_sp =
        Arc::new(Compiler::compile(&manifest, &special_tables).expect("compile 13ef"));

    let sp_id = CellId::new("T", "row\", \"y", "col 1");
    let mut o_sp = IndexMap::new();
    o_sp.insert(sp_id.clone(), ValueLiteral::Number(-1234.5));
    let r_sp = compiled_sp
        .recompute(&o_sp)
        .expect("recompute special coord + 0D format");
    assert_eq!(
        r_sp.cell_formatted(&sp_id.table, &sp_id.row, &sp_id.col)
            .unwrap(),
        "(€1,234.50)"
    );
    assert_eq!(
        r_sp.cell_value(
            &TableId::from("T"),
            &RowId::from("doubled"),
            &ColId::from("col 1")
        )
        .unwrap(),
        CellValue::Number(-2469.0)
    );
    assert_eq!(
        r_sp.parse_coordinate(&sp_id.to_string(), None, None)
            .unwrap(),
        sp_id
    );
    assert_full_parity(
        &r_sp,
        &manifest,
        &special_tables,
        &o_sp,
        FunctionRegistry::standard_ref(),
    );

    // 13g. Multi-threaded concurrent fan-out over shared Arc<CompiledModel>
    std::thread::scope(|scope| {
        let handles: Vec<_> = (1..=8)
            .map(|i| {
                let model = Arc::clone(&compiled);
                scope.spawn(move || {
                    let mut ov = IndexMap::new();
                    let val = f64::from(i) * 10.0;
                    ov.insert(CellId::new("T", "a", "c1"), ValueLiteral::Number(val));
                    let rec = model.recompute(&ov).expect("threaded recompute");
                    let b = rec
                        .cell_value(&TableId::from("T"), &RowId::from("b"), &ColId::from("c1"))
                        .unwrap();
                    assert_eq!(b, CellValue::Number(val * 2.0));
                })
            })
            .collect();
        for handle in handles {
            handle.join().expect("worker thread joined");
        }
    });
}

#[derive(Debug)]
struct ScaleFunction {
    factor: f64,
}

static SCALE_PARAMS: [ParameterDef; 1] = [ParameterDef::required(
    "x",
    "Number to scale",
    ParamKind::Scalar,
    ParamType::Number,
)];

impl ExcelFunction for ScaleFunction {
    fn name(&self) -> &'static str {
        "SCALE_FN"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Math
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        &SCALE_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let val = args[0].eval_scalar(self.name(), "x", 1, ctx)?;
        match val.strict_number() {
            Ok(n) => Ok(CellValue::number(n * self.factor)),
            Err(e) => Ok(CellValue::Error(e)),
        }
    }
}

#[derive(Debug)]
struct PickFlagFunction {
    flag: bool,
}

static PICK_FLAG_PARAMS: [ParameterDef; 1] = [ParameterDef::required(
    "x",
    "Driver input",
    ParamKind::Scalar,
    ParamType::Number,
)];

impl ExcelFunction for PickFlagFunction {
    fn name(&self) -> &'static str {
        "PICK_FLAG"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Logical
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        &PICK_FLAG_PARAMS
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
            Ok(_) => Ok(CellValue::Boolean(self.flag)),
            Err(e) => Ok(CellValue::Error(e)),
        }
    }
}

#[derive(Debug)]
struct AltTripleFunction;

static ALT_TRIPLE_PARAMS: [ParameterDef; 1] = [ParameterDef::required(
    "x",
    "Number to multiply by 10",
    ParamKind::Scalar,
    ParamType::Number,
)];

impl ExcelFunction for AltTripleFunction {
    fn name(&self) -> &'static str {
        "TRIPLE"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Math
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        &ALT_TRIPLE_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let val = args[0].eval_scalar(self.name(), "x", 1, ctx)?;
        match val.strict_number() {
            Ok(n) => Ok(CellValue::number(n * 10.0)),
            Err(e) => Ok(CellValue::Error(e)),
        }
    }
}

#[test]
fn test_custom_registry_retention_default_recompute_chaining_and_snapshot_isolation() {
    let manifest = manifest_single_sheet("S1", &["Fin"]);
    let table = make_table(
        "Fin",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("rev").with_cell("c1", CellInput::number(100.0)),
            RowSpec::new("tripled").with_expr(r#"TRIPLE(Fin["rev", @col])"#),
            RowSpec::new("plus_ten").with_expr(r#"Fin["tripled", @col] + 10"#),
        ],
    );
    let tables = vec![table];

    let mut parity_reg = FunctionRegistry::standard();
    parity_reg.register(Arc::new(TripleFunction));

    // Compile with caller-owned registry, then mutate and drop the caller's registry
    // to verify immutable snapshotting on CompiledModel.
    let compiled = {
        let mut caller_reg = FunctionRegistry::standard();
        caller_reg.register(Arc::new(TripleFunction));
        let model = Arc::new(
            Compiler::compile_with_registry(&manifest, &tables, &caller_reg)
                .expect("compile with custom registry"),
        );
        caller_reg.register(Arc::new(AltTripleFunction));
        drop(caller_reg);
        model
    };

    // Default CompiledModel::recompute uses the snapshotted compilation registry
    let mut o1 = IndexMap::new();
    o1.insert(CellId::new("Fin", "rev", "c1"), ValueLiteral::Number(40.0));
    let r1 = compiled
        .recompute(&o1)
        .expect("default recompute retains custom registry");
    assert_eq!(
        r1.cell_value(
            &TableId::from("Fin"),
            &RowId::from("tripled"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(120.0)
    );
    assert_eq!(
        r1.cell_value(
            &TableId::from("Fin"),
            &RowId::from("plus_ten"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(130.0)
    );
    assert_full_parity(&r1, &manifest, &tables, &o1, &parity_reg);

    // Chained RecomputedModel::recompute also retains the snapshotted compilation registry
    let mut o2 = IndexMap::new();
    o2.insert(CellId::new("Fin", "rev", "c1"), ValueLiteral::Number(-15.0));
    let r2 = r1
        .recompute(&o2)
        .expect("chained recompute retains custom registry");
    assert_eq!(
        r2.cell_value(
            &TableId::from("Fin"),
            &RowId::from("tripled"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(-45.0)
    );
    assert_eq!(
        r2.cell_value(
            &TableId::from("Fin"),
            &RowId::from("plus_ten"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(-35.0)
    );
    assert_full_parity(&r2, &manifest, &tables, &o2, &parity_reg);

    // Scenario 5: PartialEq, Debug, Clone, and Send + Sync bounds on CompiledModel & RecomputedModel
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<CompiledModel>();
    assert_send_sync::<RecomputedModel>();
    assert_send_sync::<FunctionRegistry>();

    let compiled_second = Compiler::compile_with_registry(&manifest, &tables, &parity_reg)
        .expect("second identical custom compile");
    assert_eq!(*compiled, compiled_second);
    assert!(!format!("{compiled:?}").is_empty());
    assert!(!format!("{r2:?}").is_empty());
    assert!(!format!("{parity_reg:?}").is_empty());
    let cloned_model = (*compiled).clone();
    assert_eq!(*compiled, cloned_model);

    let std_table = make_table(
        "Std",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("a").with_cell("c1", CellInput::number(2.0)),
            RowSpec::new("b").with_expr(r#"Std["a", @col] + 3"#),
        ],
    );
    let std_manifest = manifest_single_sheet("S1", &["Std"]);
    let std_1 = Compiler::compile(&std_manifest, std::slice::from_ref(&std_table))
        .expect("standard compile 1");
    let std_2 = Compiler::compile(&std_manifest, &[std_table]).expect("standard compile 2");
    assert_eq!(std_1, std_2);
    assert!(!format!("{std_1:?}").is_empty());
}

#[test]
fn test_recompute_with_registry_override_persists_across_chains_and_diagnostics() {
    let manifest = manifest_single_sheet("S1", &["T"]);
    let table = make_table(
        "T",
        vec![ColumnSpec::new("c1")],
        vec![
            RowSpec::new("driver").with_cell("c1", CellInput::number(5.0)),
            RowSpec::new("unrelated").with_cell("c1", CellInput::number(1.0)),
            RowSpec::new("scaled").with_expr(r#"SCALE_FN(T["driver", @col])"#),
            RowSpec::new("div0_src").with_expr("1 / 0"),
            RowSpec::new("na_src").with_expr("NA()"),
            RowSpec::new("gated").with_expr(
                r#"IF(PICK_FLAG(T["driver", @col]), T["div0_src", @col], T["na_src", @col])"#,
            ),
            RowSpec::new("unrelated_out").with_expr(r#"T["unrelated", @col] + 1"#),
        ],
    );
    let tables = vec![table];

    let mut reg_a = FunctionRegistry::standard();
    reg_a.register(Arc::new(ScaleFunction { factor: 2.0 }));
    reg_a.register(Arc::new(PickFlagFunction { flag: true }));

    let mut reg_b = FunctionRegistry::standard();
    reg_b.register(Arc::new(ScaleFunction { factor: 10.0 }));
    reg_b.register(Arc::new(PickFlagFunction { flag: false }));

    let compiled = Arc::new(
        Compiler::compile_with_registry(&manifest, &tables, &reg_a).expect("compile with reg_a"),
    );

    let div0_src = CellId::new("T", "div0_src", "c1");
    let na_src = CellId::new("T", "na_src", "c1");
    let gated = CellId::new("T", "gated", "c1");

    // Base compiled uses reg_a
    assert_eq!(
        compiled
            .cell_value(
                &TableId::from("T"),
                &RowId::from("scaled"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Number(10.0)
    );
    let base_diags = compiled
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::RuntimeError]),
            ..Default::default()
        })
        .unwrap();
    let base_gated = base_diags
        .iter()
        .find(|d| d.coordinate.as_ref() == Some(&gated))
        .unwrap();
    assert_eq!(base_gated.origin, Some(RuntimeErrorOrigin::Propagated));
    assert_eq!(base_gated.root_causes, vec![div0_src.clone()]);
    let base_na = base_diags
        .iter()
        .find(|d| d.coordinate.as_ref() == Some(&na_src))
        .unwrap();
    assert_eq!(base_na.severity, DiagnosticSeverity::Warning);

    // Override with reg_b, then mutate caller reg_b to confirm snapshot isolation
    let mut o1 = IndexMap::new();
    o1.insert(CellId::new("T", "driver", "c1"), ValueLiteral::Number(7.0));
    let r1 = {
        let mut reg_b_mut = reg_b.clone();
        let view = compiled
            .recompute_with_registry(&o1, &reg_b_mut)
            .expect("recompute_with_registry reg_b");
        reg_b_mut.register(Arc::new(ScaleFunction { factor: 999.0 }));
        reg_b_mut.register(Arc::new(PickFlagFunction { flag: true }));
        drop(reg_b_mut);
        view
    };

    assert_eq!(
        r1.cell_value(
            &TableId::from("T"),
            &RowId::from("scaled"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(70.0)
    );
    assert_eq!(
        r1.cell_value(
            &TableId::from("T"),
            &RowId::from("gated"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Error(ExcelError::Na)
    );
    assert!(r1.has_errors());
    let r1_diags = r1
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::RuntimeError]),
            ..Default::default()
        })
        .unwrap();
    let r1_gated = r1_diags
        .iter()
        .find(|d| d.coordinate.as_ref() == Some(&gated))
        .unwrap();
    assert_eq!(r1_gated.origin, Some(RuntimeErrorOrigin::Propagated));
    assert_eq!(r1_gated.root_causes, vec![na_src.clone()]);
    let r1_na = r1_diags
        .iter()
        .find(|d| d.coordinate.as_ref() == Some(&na_src))
        .unwrap();
    assert_eq!(r1_na.severity, DiagnosticSeverity::Error);
    assert_eq!(r1_na.is_explicit_na, Some(true));
    let r1_errors = r1.errors();
    let r1_gated_err = r1_errors.iter().find(|e| e.coordinate == gated).unwrap();
    assert_eq!(r1_gated_err.origin, RuntimeErrorOrigin::Propagated);
    assert_eq!(r1_gated_err.root_causes, vec![na_src.clone()]);
    let r1_check = r1.check(&CheckOptions::default()).unwrap();
    assert_eq!(r1_check.error_count, 3);
    assert_eq!(r1_check.root_error_count, 2);
    assert_eq!(r1_check.warning_count, 0);

    // Chained r1.recompute(&o2) keeps reg_b for evaluation and diagnostics
    let mut o2 = IndexMap::new();
    o2.insert(CellId::new("T", "driver", "c1"), ValueLiteral::Number(9.0));
    let r2 = r1.recompute(&o2).expect("chained recompute persists reg_b");
    assert_eq!(
        r2.cell_value(
            &TableId::from("T"),
            &RowId::from("scaled"),
            &ColId::from("c1")
        )
        .unwrap(),
        CellValue::Number(90.0)
    );
    assert_full_parity(&r2, &manifest, &tables, &o2, &reg_b);
    let r2_diags = r2
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::RuntimeError]),
            ..Default::default()
        })
        .unwrap();
    let r2_gated = r2_diags
        .iter()
        .find(|d| d.coordinate.as_ref() == Some(&gated))
        .unwrap();
    assert_eq!(r2_gated.origin, Some(RuntimeErrorOrigin::Propagated));
    assert_eq!(r2_gated.root_causes, vec![na_src.clone()]);
    assert!(r2.has_errors());
    let r2_gated_err = r2
        .errors()
        .into_iter()
        .find(|e| e.coordinate == gated)
        .unwrap();
    assert_eq!(r2_gated_err.origin, RuntimeErrorOrigin::Propagated);
    assert_eq!(r2_gated_err.root_causes, vec![na_src.clone()]);
    let r2_check = r2.check(&CheckOptions::default()).unwrap();
    assert_eq!(r2_check.error_count, 3);
    assert_eq!(r2_check.root_error_count, 2);
    assert_eq!(r2_check.warning_count, 0);

    // Base compiled model still uses reg_a
    let base_r = compiled.recompute(&o2).expect("base still uses reg_a");
    assert_eq!(
        base_r
            .cell_value(
                &TableId::from("T"),
                &RowId::from("scaled"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Number(18.0)
    );
    assert_full_parity(&base_r, &manifest, &tables, &o2, &reg_a);

    // Override custom-compiled model back to FunctionRegistry::standard_ref()
    let mut o_unrelated = IndexMap::new();
    o_unrelated.insert(
        CellId::new("T", "unrelated", "c1"),
        ValueLiteral::Number(99.0),
    );
    let r_std = compiled
        .recompute_with_registry(&o_unrelated, FunctionRegistry::standard_ref())
        .expect("recompute_with_registry(standard_ref) succeeds on unrelated override");
    assert_eq!(
        r_std
            .cell_value(
                &TableId::from("T"),
                &RowId::from("unrelated_out"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Number(100.0)
    );

    // Diagnostics on r_std run with standard_ref() (not reg_a), so PICK_FLAG is unknown -> gated is Root
    let r_std_diags = r_std
        .diagnostics(&DiagnosticFilter {
            codes: Some(vec![DiagnosticCode::RuntimeError]),
            ..Default::default()
        })
        .unwrap();
    let r_std_gated = r_std_diags
        .iter()
        .find(|d| d.coordinate.as_ref() == Some(&gated))
        .unwrap();
    assert_eq!(r_std_gated.origin, Some(RuntimeErrorOrigin::Root));
    assert!(r_std_gated.root_causes.is_empty());
    let r_std_errors = r_std.errors();
    let r_std_gated_err = r_std_errors.iter().find(|e| e.coordinate == gated).unwrap();
    assert_eq!(r_std_gated_err.origin, RuntimeErrorOrigin::Root);
    assert!(r_std_gated_err.root_causes.is_empty());
    assert!(r_std.has_errors());
    let r_std_check = r_std.check(&CheckOptions::default()).unwrap();
    assert_eq!(r_std_check.error_count, 2);
    assert_eq!(r_std_check.root_error_count, 2);
    assert_eq!(r_std_check.warning_count, 1);

    // Chained recompute on r_std still handles standard formulas without falling back to reg_a
    let mut o_unrelated_2 = IndexMap::new();
    o_unrelated_2.insert(
        CellId::new("T", "unrelated", "c1"),
        ValueLiteral::Number(123.0),
    );
    let r_std_2 = r_std
        .recompute(&o_unrelated_2)
        .expect("chained recompute on r_std works for standard cells");
    assert_eq!(
        r_std_2
            .cell_value(
                &TableId::from("T"),
                &RowId::from("unrelated_out"),
                &ColId::from("c1")
            )
            .unwrap(),
        CellValue::Number(124.0)
    );

    // Chained recompute on r_std stays on standard_ref() and fails with UnknownFunction on custom cell
    let mut o_custom_dep = IndexMap::new();
    o_custom_dep.insert(CellId::new("T", "driver", "c1"), ValueLiteral::Number(12.0));
    let err = r_std
        .recompute(&o_custom_dep)
        .expect_err("r_std must not fall back to base reg_a");
    assert!(matches!(
        err,
        CompilerError::Eval(EvalError::Function { ref source, .. })
            if matches!(
                **source,
                FunctionError::UnknownFunction(ref name)
                    if name == "SCALE_FN" || name == "PICK_FLAG"
            )
    ));

    // Also verify overriding a custom RecomputedModel (r1) back to standard_ref() stays on standard_ref()
    let r1_std = r1
        .recompute_with_registry(&o_unrelated, FunctionRegistry::standard_ref())
        .expect("r1 override to standard_ref succeeds on unrelated override");
    let err_r1_std = r1_std
        .recompute(&o_custom_dep)
        .expect_err("r1_std must not fall back to reg_b or reg_a");
    assert!(matches!(
        err_r1_std,
        CompilerError::Eval(EvalError::Function { ref source, .. })
            if matches!(
                **source,
                FunctionError::UnknownFunction(ref name)
                    if name == "SCALE_FN" || name == "PICK_FLAG"
            )
    ));
}
