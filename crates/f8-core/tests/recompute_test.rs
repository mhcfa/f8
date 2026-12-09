#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::sync::Arc;

use indexmap::IndexMap;

use f8_core::compiler::eval::EvalError;
use f8_core::compiler::ir::CellId;
use f8_core::compiler::{Compiler, CompilerError, InspectionError, RecomputedModel};
use f8_core::functions::error::FunctionError;
use f8_core::functions::registry::FunctionRegistry;
use f8_core::functions::traits::{
    EvalContext, ExcelFunction, FunctionArg, FunctionCategory, ParamKind, ParamType, ParameterDef,
};
use f8_core::model::error::ModelError;
use f8_core::model::format::{CurrencyCode, FormatPreset};
use f8_core::model::id::{ColId, RowId, TableId};
use f8_core::model::manifest::{BandSpec, LaneSpec, ProjectManifest, SheetSpec};
use f8_core::model::table::{CellInput, ColumnSpec, RowSpec, TableSpec, ValueLiteral};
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
                    data_row
                        .cells
                        .insert(data_col.id.clone(), CellInput::Literal(lit.clone()));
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
        CompilerError::Eval(EvalError::Function { .. } | EvalError::Type { .. })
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
        Err(CompilerError::Eval(
            EvalError::Function { .. } | EvalError::Type { .. }
        ))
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
        f8_core::compiler::apply_unit_suffix(
            r1.cell_formatted(
                &TableId::from("Fin"),
                &RowId::from("tripled"),
                &ColId::from("c1")
            )
            .unwrap(),
            "M",
        ),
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
