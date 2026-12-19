"""End-to-end Python parity tests for Tier-1 Hard Compiler Safety (Scenario 8)."""

from __future__ import annotations

import pytest
from f8 import Cell, F8Error, Model, SpecificationError, cf


def _nested_if(depth: int) -> str:
    expr = "1"
    for _ in range(depth):
        expr = f"IF(TRUE, {expr}, 0)"
    return expr


def _pad_xlookup_formula(target_clean_len: int) -> str:
    base = 'XLOOKUP(1, T["k1".."k2", "c1"], T["k1".."k2", "c1"])'
    # Probe lowered length: `=XLOOKUP(1,$B$4:$B$5,$B$4:$B$5)` -> 31 UTF-16 code units
    probe = Model("Probe")
    pt = probe.add_sheet("Sheet1").add_table("T", "Title")
    pt.add_column("c1", header="C1")
    pt.add_row("k1", cells={"c1": 1.0})
    pt.add_row("k2", cells={"c1": 2.0})
    pt.add_row("out", cells={"c1": Cell(expr=base)})
    compiled_probe = probe.compile()
    lowered = compiled_probe.inspect_cell("T", "out", "c1")["excel_formula"]
    assert lowered is not None
    rem = target_clean_len - len(lowered)

    parts = [base]
    chunk_args = 250
    chunk_cost = 5 + chunk_args * 10 + (chunk_args - 1) + 1
    chunk_expr = "SUM(" + ", ".join(["1234567890"] * chunk_args) + ")"
    while rem >= chunk_cost + 2:
        parts.append(chunk_expr)
        rem -= chunk_cost
    if rem >= 20:
        count = min((rem - 6) // 11, 250)
        if count >= 1:
            cost = 5 + count * 10 + (count - 1) + 1
            if rem >= cost + 2 or rem == cost:
                parts.append("SUM(" + ", ".join(["1234567890"] * count) + ")")
                rem -= cost
    while rem > 0:
        if rem == 3:
            parts.append("10")
            rem -= 3
        elif rem == 1:
            parts[-1] = parts[-1] + "0"
            rem -= 1
        else:
            parts.append("1")
            rem -= 2
    return " + ".join(parts)


def test_pass1_degenerate_tables_raise_specification_error() -> None:
    m_cols = Model("DegenerateCols")
    t_cols = m_cols.add_sheet("Main").add_table("T", "Gutter Only Cols")
    t_cols.add_column_gutter()
    t_cols.add_row("r1")
    with pytest.raises(SpecificationError) as exc_cols:
        m_cols.compile()
    assert exc_cols.value.table == "T"
    assert "no data columns" in str(exc_cols.value)

    m_rows = Model("DegenerateRows")
    t_rows = m_rows.add_sheet("Main").add_table("T", "No Data Rows")
    t_rows.add_column("c1", header="C1")
    t_rows.add_section_header("Section")
    t_rows.add_row_gutter()
    with pytest.raises(SpecificationError) as exc_rows:
        m_rows.compile()
    assert exc_rows.value.table == "T"
    assert "no data rows" in str(exc_rows.value)


def test_pass1_long_note_and_string_raise_specification_error() -> None:
    # 32,714 UTF-16 note (surrogate pairs: 16,357 emoji = 32,714 UTF-16 > 32,713)
    m_note = Model("LongNote")
    t_note = m_note.add_sheet("Main").add_table("T", "Long Note")
    t_note.add_column("c1", header="C1")
    t_note.add_row("r1", cells={"c1": Cell(value=1.0, note="\U0001f600" * 16_357)})
    with pytest.raises(SpecificationError) as exc_note:
        m_note.compile()
    assert exc_note.value.table == "T"
    assert "32714" in str(exc_note.value)
    assert "32713" in str(exc_note.value)

    # 32,768 UTF-16 static cell string literal
    m_str = Model("LongString")
    t_str = m_str.add_sheet("Main").add_table("T", "Long String")
    t_str.add_column("c1", header="C1")
    t_str.add_row("r1", cells={"c1": "a" * 32_768})
    with pytest.raises(SpecificationError) as exc_str:
        m_str.compile()
    assert exc_str.value.table == "T"
    assert "32768" in str(exc_str.value)

    # Recompute oversized string override (32,768 UTF-16) also raises SpecificationError
    m_ok = Model("RecomputeLongString")
    t_ok = m_ok.add_sheet("Main").add_table("T", "OK")
    t_ok.add_column("c1", header="C1")
    t_ok.add_row("r1", cells={"c1": "ok"})
    compiled = m_ok.compile()
    with pytest.raises(SpecificationError) as exc_recomp:
        compiled.recompute({("T", "r1", "c1"): "\U0001f600" * 16_384})
    assert exc_recomp.value.table == "T"
    assert "32768" in str(exc_recomp.value)


def test_pass1_shadowed_conditional_format_raises_specification_error() -> None:
    m = Model("ShadowedCF")
    t = m.add_sheet("Main").add_table("T", "CF")
    t.add_column("c1", header="C1")
    t.add_row("r1", cells={"c1": 15.0})
    t.add_conditional_format("r1", cf.cell_is("greater_than", 0.0, tone="positive"))
    t.add_conditional_format("r1", cf.cell_is("greater_than", 10.0, tone="warning"))
    with pytest.raises(SpecificationError) as exc:
        m.compile()
    assert exc.value.table == "T"
    assert "completely shadowed" in str(exc.value)
    assert "#0" in str(exc.value)


def test_pass4a_duplicate_aggregation_ref_raises_f8_error() -> None:
    m = Model("DupAgg")
    t = m.add_sheet("Main").add_table("T", "Agg")
    t.add_column("c1", header="C1")
    t.add_row("r1", cells={"c1": 10.0})
    t.add_row("r2", cells={"c1": 20.0})
    t.add_row("r3", cells={"c1": 30.0})
    t.add_row("out", cells={"c1": Cell(expr='SUM(T["r1".."r2", @col], T["r2".."r3", @col])')})
    with pytest.raises(F8Error) as exc:
        m.compile()
    assert not isinstance(exc.value, SpecificationError)
    assert "duplicate cell reference" in str(exc.value)


def test_pass4a_ast_limits_raise_f8_error() -> None:
    # 1. Nesting depth 65
    m_nest = Model("DeepNest")
    t_nest = m_nest.add_sheet("Main").add_table("T", "Nest")
    t_nest.add_column("c1", header="C1")
    t_nest.add_row("r1", cells={"c1": Cell(expr=_nested_if(65))})
    with pytest.raises(F8Error) as exc_nest:
        m_nest.compile()
    assert not isinstance(exc_nest.value, SpecificationError)
    assert "nesting depth (65)" in str(exc_nest.value)

    # 2. Formula string literal 256 UTF-16
    m_lit = Model("LongFormulaLit")
    t_lit = m_lit.add_sheet("Main").add_table("T", "Lit")
    t_lit.add_column("c1", header="C1")
    t_lit.add_row("r1", cells={"c1": Cell(expr='"' + ("\U0001f600" * 128) + '"')})
    with pytest.raises(F8Error) as exc_lit:
        m_lit.compile()
    assert not isinstance(exc_lit.value, SpecificationError)
    assert "256 UTF-16" in str(exc_lit.value)

    # 3. Argument count 256
    m_args = Model("TooManyArgs")
    t_args = m_args.add_sheet("Main").add_table("T", "Args")
    t_args.add_column("c1", header="C1")
    t_args.add_row("r1", cells={"c1": Cell(expr="SUM(" + ", ".join(["1"] * 256) + ")")})
    with pytest.raises(F8Error) as exc_args:
        m_args.compile()
    assert not isinstance(exc_args.value, SpecificationError)
    assert "expected at most 255, found 256" in str(exc_args.value)


def test_pass6a_lowered_formula_length_with_xlfn_raises_f8_error() -> None:
    # Exact boundary: 8,186 clean + 6 (_xlfn.) = 8,192 -> compiles and emits cleanly
    m_ok = Model("ExactFormulaLen")
    t_ok = m_ok.add_sheet("Sheet1").add_table("T", "Title")
    t_ok.add_column("c1", header="C1")
    t_ok.add_row("k1", cells={"c1": 1.0})
    t_ok.add_row("k2", cells={"c1": 2.0})
    t_ok.add_row("out", cells={"c1": Cell(expr=_pad_xlookup_formula(8_186))})
    compiled = m_ok.compile()
    assert len(compiled.emit_workbook()) > 0

    # Over boundary: 8,190 clean + 6 (_xlfn.) = 8,196 > 8,192 -> F8Error
    m_over = Model("OverFormulaLen")
    t_over = m_over.add_sheet("Sheet1").add_table("T", "Title")
    t_over.add_column("c1", header="C1")
    t_over.add_row("k1", cells={"c1": 1.0})
    t_over.add_row("k2", cells={"c1": 2.0})
    t_over.add_row("out", cells={"c1": Cell(expr=_pad_xlookup_formula(8_190))})
    with pytest.raises(F8Error) as exc_over:
        m_over.compile()
    assert not isinstance(exc_over.value, SpecificationError)
    assert "8196 UTF-16" in str(exc_over.value)
    assert "8192" in str(exc_over.value)
