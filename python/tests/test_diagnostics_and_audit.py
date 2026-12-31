"""Comprehensive tests for Increment 1 diagnostics, audit fixes, and SDK parity."""

from __future__ import annotations

import copy
import inspect
import pickle
from collections.abc import Callable
from operator import methodcaller
from typing import cast

import pytest
from f8 import (
    Band,
    Cell,
    CheckReport,
    DependencyTraceFormat,
    Diagnostic,
    DiagnosticCode,
    DiagnosticSeverity,
    EmissionError,
    F8Error,
    InspectionError,
    Lane,
    Model,
    ModelMarkdownDetail,
    ModelView,
    PrintSetup,
    SpecificationError,
    TableViewMode,
)


def test_scenario_1_ast_error_origin_tracing_and_ordering() -> None:
    model = Model("OriginModel")
    sheet = model.add_sheet("Main")
    tbl = sheet.add_table("T", "Origin")
    tbl.add_column("c1", header="C1")
    tbl.add_row("err_div0", cells={"c1": Cell(expr="1 / 0")})
    tbl.add_row("guarded_na", cells={"c1": Cell(expr="NA()")})
    tbl.add_row("ret", cells={"c1": 42.0})
    tbl.add_row("case_a", cells={"c1": Cell(expr='IF(TRUE, LN(-1), T["err_div0", @col])')})
    tbl.add_row("case_b", cells={"c1": Cell(expr='IFERROR(T["err_div0", @col], 1) / 0')})
    tbl.add_row(
        "case_c",
        cells={"c1": Cell(expr='COUNT(T["err_div0".."err_div0", @col]) + LN(-1)')},
    )
    tbl.add_row("case_d", cells={"c1": Cell(expr='(1 / 0) + T["guarded_na", @col]')})
    tbl.add_row(
        "case_e",
        cells={
            "c1": Cell(expr='XLOOKUP(999, T["err_div0".."err_div0", @col], T["ret".."ret", @col])')
        },
    )
    tbl.add_row("case_f", cells={"c1": Cell(expr='T["err_div0", @col] + 5')})

    compiled = model.compile()
    diags: list[Diagnostic] = compiled.diagnostics(codes=["RUNTIME_ERROR"])
    by_row = {d["coordinate"]["row"]: d for d in diags if d["coordinate"] is not None}

    for row in ("err_div0", "case_a", "case_b", "case_c", "case_d", "case_e"):
        assert by_row[row]["origin"] == "root"
        assert by_row[row]["root_causes"] == []
        assert by_row[row]["severity"] == "error"

    assert by_row["case_f"]["origin"] == "propagated"
    assert by_row["case_f"]["root_causes"] == [{"table": "T", "row": "err_div0", "col": "c1"}]

    assert by_row["guarded_na"]["severity"] == "warning"
    assert by_row["guarded_na"]["is_explicit_na"] is True

    # diagnostics(): error roots -> error propagated -> warning NA()
    assert diags[-1]["coordinate"] == {"table": "T", "row": "guarded_na", "col": "c1"}
    prop_idx = next(i for i, d in enumerate(diags) if d["origin"] == "propagated")
    assert all(d["origin"] == "root" and d["severity"] == "error" for d in diags[:prop_idx])

    # errors(): all roots (error roots then warning roots) -> propagated cascades
    errs = compiled.errors()
    err_prop_idx = next(i for i, e in enumerate(errs) if e["origin"] == "propagated")
    assert all(e["origin"] == "root" for e in errs[:err_prop_idx])
    assert errs[err_prop_idx - 1]["coordinate"]["row"] == "guarded_na"


def test_scenario_2_explicit_na_severity_escalation_and_strict_emission() -> None:
    def build(with_avg: bool) -> Model:
        m = Model("NaModel")
        s = m.add_sheet("Main")
        t = s.add_table("Val", "Valuation")
        t.add_column("c1", header="C1")
        t.add_row("ev", cells={"c1": 100.0})
        t.add_row("ebitda", cells={"c1": -5.0})
        t.add_row(
            "mult",
            cells={
                "c1": Cell(
                    expr='IF(Val["ebitda", @col] > 0, Val["ev", @col] / Val["ebitda", @col], NA())'
                )
            },
        )
        t.add_row("trapped", cells={"c1": Cell(expr='IFERROR(Val["mult", @col], 0)')})
        if with_avg:
            t.add_row("avg_m", cells={"c1": Cell(expr='AVERAGE(Val["mult".."mult", @col])')})
        return m

    m1 = build(False).compile()
    r1 = m1.check()
    assert isinstance(r1, CheckReport)
    assert r1.status == "warnings"
    assert r1.error_count == 0
    assert r1.root_error_count == 0
    assert r1.warning_count == 1
    assert not m1.has_errors()
    assert m1.emit_workbook({"strict": True})[:2] == b"PK"

    m2 = build(True).compile()
    r2 = m2.check()
    assert r2.status == "errors"
    assert r2.error_count == 2
    assert r2.root_error_count == 1
    assert r2.warning_count == 0
    assert m2.has_errors()
    roots = m2.diagnostics(severity="error", roots_only=True)
    assert len(roots) == 1
    assert roots[0]["coordinate"] == {"table": "Val", "row": "mult", "col": "c1"}
    assert roots[0]["is_explicit_na"] is True
    with pytest.raises(EmissionError) as exc_info:
        m2.emit_workbook({"strict": True})
    assert "2 runtime error(s)" in str(exc_info.value)
    assert "1 root(s)" in str(exc_info.value)


def test_scenario_3_bounded_check_report_immutability_equality_and_markdown() -> None:
    model = Model("TriageModel")
    s_err = model.add_sheet("Errors")
    t_err = s_err.add_table("Errs", "Cascades")
    for c in ("r", "p1", "p2", "p3"):
        t_err.add_column(c, header=c.upper())
    for i in range(1, 11):
        t_err.add_row(
            f"row_{i:02d}",
            cells={
                "r": Cell(expr="1 / 0"),
                "p1": Cell(expr='Errs[@row, "r"] + 1'),
                "p2": Cell(expr='Errs[@row, "p1"] + 1'),
                "p3": Cell(expr='Errs[@row, "p2"] + 1'),
            },
        )

    s_wide = model.add_sheet(
        "WidePrint",
        print=PrintSetup(paper_size="letter", orientation="portrait", fit="fit_width"),
    )
    t_wide = s_wide.add_table("Wide", "Wide")
    for c in range(1, 21):
        t_wide.add_column(f"c{c}", header=f"Col{c}")
    t_wide.add_row("r1", cells={f"c{c}": float(c) for c in range(1, 21)})

    compiled = model.compile()
    report = compiled.check()
    report2 = compiled.check()

    assert report == report2
    assert report != "not a report"
    assert "CheckReport(status='errors'" in repr(report)

    assert report.status == "errors"
    assert report.error_count == 40
    assert report.root_error_count == 10
    assert report.warning_count >= 1

    rt_item = next(
        item
        for item in report.items
        if item["code"] == "RUNTIME_ERROR" and item["severity"] == "error"
    )
    assert rt_item["count"] == 40
    assert rt_item["root_count"] == 10
    assert len(rt_item["affected_targets"]) == 5
    assert rt_item["truncated_count"] == 5
    assert rt_item["next_action"] == {
        "kind": "diagnostics",
        "codes": ["RUNTIME_ERROR"],
        "severity": "error",
        "roots_only": True,
        "sheets": [],
        "tables": [],
    }

    # Immutability & defensive copy guarantees
    attr_name = "status"
    with pytest.raises(AttributeError):
        setattr(report, attr_name, "clean")
    with pytest.raises(AttributeError):
        delattr(report, attr_name)
    mutated_items = report.items
    mutated_items.clear()
    assert len(report.items) >= 2
    mutated_dict = report.to_dict()
    mutated_dict["items"].clear()
    assert len(report.to_dict()["items"]) >= 2

    md = report.to_markdown()
    assert methodcaller("_repr_markdown_")(report) == md
    assert 'model.diagnostics(codes=["RUNTIME_ERROR"], severity="error", roots_only=True)' in md
    assert 'model.to_markdown("layout", sheets=["WidePrint"])' in md
    assert "(+5 more)" in md


def test_scenario_4_and_5_recomputed_symmetry_model_view_and_strict_emission() -> None:
    model = Model("RecompSym")
    sheet = model.add_sheet(
        "Main",
        print=PrintSetup(paper_size="letter", orientation="portrait", fit="fit_width"),
    )
    tbl = sheet.add_table("Calc", "Calc")
    for c in range(1, 21):
        tbl.add_column(f"c{c}", header=f"C{c}")
    tbl.add_row("num", cells={f"c{c}": 100.0 for c in range(1, 21)})
    tbl.add_row("den", cells={f"c{c}": 4.0 for c in range(1, 21)})
    tbl.add_row("rat", expr='Calc["num", @col] / Calc["den", @col]')
    tbl.add_row("dbl", expr='Calc["rat", @col] * 2')

    compiled = model.compile()
    assert isinstance(compiled, ModelView)
    assert not compiled.has_errors()
    base_report = compiled.check()
    assert base_report.status == "warnings"

    noop = compiled.recompute({})
    assert isinstance(noop, ModelView)
    assert noop.check() == base_report
    assert not noop.has_errors()

    div0 = compiled.recompute({("Calc", "den", "c1"): 0.0})
    assert div0.has_errors()
    div0_report = div0.check()
    assert div0_report.status == "errors"
    assert div0_report.error_count == 2
    assert div0_report.root_error_count == 1
    assert div0_report.warning_count == base_report.warning_count
    assert not compiled.has_errors()
    assert compiled.check() == base_report


def test_scenario_6_layout_diagnostics_and_layout_markdown() -> None:
    model = Model("LayoutCalib")
    # Subtitle overflow vs clean spill & header clip on grid
    s_sub = model.add_sheet("Subs")
    t_clip = s_sub.add_table("SubClip", "SubClip", subtitle="A" * 30)
    t_clip.add_column("c1", header="C1")
    t_clip.add_column("c2", header="C2")
    t_clip.add_row("r1", cells={"c1": 1.0, "c2": 2.0})

    t_right = s_sub.add_table("SubRight", "SubRight")
    t_right.add_column("c1", header="C1")
    t_right.add_row("r1", cells={"c1": 1.0})

    t_clean = s_sub.add_table("SubClean", "SubClean", subtitle="B" * 20)
    t_clean.add_column("c1", header="C1")
    t_clean.add_row("r1", cells={"c1": 1.0})

    s_sub.set_bands([Band([Lane([t_clip]), Lane([t_right])]), t_clean])

    s_grid = model.add_sheet("Grid", layout="grid", col_width=12.0)
    t_grid = s_grid.add_table("GridInf", "Grid")
    t_grid.add_column("item", role="descriptor", header="Item")
    t_grid.add_column("m1", group="Very Long Group Banner Label", header="M1")
    t_grid.add_row("r_txt", cells={"item": "A", "m1": "Twenty Five Char Text Val"})

    compiled = model.compile()
    sub_diags = compiled.diagnostics(codes=["SUBTITLE_OVERFLOW"])
    assert [d["table"] for d in sub_diags] == ["SubClip"]
    hdr_diags = compiled.diagnostics(codes=["HEADER_CLIP"])
    assert [d["table"] for d in hdr_diags] == ["GridInf"]
    inf_diags = compiled.diagnostics(codes=["GRID_MEASURE_TEXT_INFLATION"])
    assert [d["coordinate"] for d in inf_diags] == [
        {"table": "GridInf", "row": "r_txt", "col": "m1"}
    ]
    md_layout = compiled.to_markdown("layout")
    assert "## Diagnostics" in md_layout
    assert "SUBTITLE_OVERFLOW" in md_layout
    assert "GRID_MEASURE_TEXT_INFLATION" in md_layout


def test_scenario_7_formula_complexity_vector_overrides_and_unreferenced_inputs() -> None:
    model = Model("LintPy")
    s = model.add_sheet("Main")
    fc = s.add_table("FC", "FC")
    fc.add_column("c1", header="C1")
    for i in range(1, 51):
        fc.add_row(f"r{i}", cells={"c1": float(i)})
    fc.add_row("sum50", cells={"c1": Cell(expr='SUM(FC["r1".."r50", @col])')})
    chain = " + ".join(f'FC["r{i}", @col]' for i in range(1, 22))
    fc.add_row("chain21", cells={"c1": Cell(expr=chain)})

    vo = s.add_table("VO", "VO")
    vo.add_column("m1", header="M1")
    vo.add_column("m2", header="M2")
    vo.add_column("m3", header="M3")
    vo.add_column("m4", header="M4")
    vo.add_row("flf", expr="10", cells={"m2": 99.0})
    vo.add_row("f0d_l_finh", expr="10", cells={"m1": Cell(expr="1 + 1"), "m2": 88.0})
    vo.add_row("f0d_finh_l_finh", expr="10", cells={"m1": Cell(expr="1 + 1"), "m3": 66.0})
    vo.add_row(
        "all_overridden",
        expr="10",
        cells={
            "m1": Cell(expr="1 + 1"),
            "m2": 77.0,
            "m3": Cell(expr="3 + 3"),
            "m4": Cell(expr="4 + 4"),
        },
    )
    vo.add_row("lff", expr="10", cells={"m1": 99.0})
    vo.add_row("fnullf", expr="10", cells={"m2": None})

    inp = s.add_table("Inputs", "Inputs")
    inp.add_column("v", header="V")
    inp.add_row("used", cells={"v": 10.0})
    inp.add_row("unused", cells={"v": 20.0})

    disp = s.add_table("Display", "Display")
    disp.add_column("v", header="V")
    disp.add_row("out", cells={"v": Cell(expr='Inputs["used", "v"] * 2')})
    disp.add_row("disp_lit", cells={"v": 5.0})

    compiled = model.compile()
    fc_diags = compiled.diagnostics(codes=["FORMULA_COMPLEXITY"])
    assert [d["coordinate"] for d in fc_diags] == [{"table": "FC", "row": "chain21", "col": "c1"}]
    assert "21 syntactic references" in fc_diags[0]["message"]
    assert [d["coordinate"] for d in compiled.diagnostics(codes=["VECTOR_LITERAL_OVERRIDE"])] == [
        {"table": "VO", "row": "flf", "col": "m2"},
        {"table": "VO", "row": "f0d_finh_l_finh", "col": "m3"},
    ]
    assert compiled.diagnostics(codes=["UNREFERENCED_INPUT"]) == []
    assert compiled.unreferenced_inputs(tables=["Inputs"]) == [
        {"table": "Inputs", "row": "unused", "col": "v"}
    ]
    rep = compiled.check(input_tables=["Inputs"])
    unref_item = next(item for item in rep.items if item["code"] == "UNREFERENCED_INPUT")
    assert unref_item["count"] == 1
    assert unref_item["next_action"] == {"kind": "unreferenced_inputs", "tables": ["Inputs"]}


def test_scenario_8_summary_disjoint_counts_and_notes() -> None:
    model = Model("SumNotes")
    s = model.add_sheet("Main")
    t = s.add_table("T", "Summary")
    t.add_column("desc", role="descriptor", header="Desc")
    t.add_column("m1", header="M1")
    t.add_column("m2", header="M2")
    t.add_section_header("Sec", note="Section note")
    t.add_row("r1", cells={"desc": "Label", "m1": 10.0, "m2": "Txt"})
    t.add_row("r2", cells={"desc": None, "m1": True, "m2": None})
    t.add_row(
        "r3",
        cells={
            "desc": Cell(expr='"Dyn"'),
            "m1": Cell(expr='T["r1", "m1"] * 2', note="Cell note"),
            "m2": Cell(expr="1 / 0"),
        },
    )

    compiled = model.compile()
    summary = compiled.summary()
    assert summary["total_cells"] == 9
    assert summary["total_measure_inputs"] == 3
    assert summary["total_formula_cells"] == 3
    assert summary["total_descriptor_cells"] == 1
    assert summary["total_empty_cells"] == 2
    assert summary["error_count"] == 1
    assert summary["root_error_count"] == 1
    assert summary["warning_count"] == 0
    assert summary["diagnostics_by_code"] == {"RUNTIME_ERROR": 1}

    inspected = compiled.inspect_table("T")
    assert inspected["rows"][0]["note"] == "Section note"
    assert inspected["rows"][1]["note"] is None
    assert inspected["cells"]['T["r3", "m1"]']["note"] == "Cell note"
    assert inspected["cells"]['T["r3", "m2"]']["note"] is None


def test_scenario_9_and_10_dependency_tree_and_strict_python_validation() -> None:
    model = Model("DagPy")
    s = model.add_sheet("Main")
    t = s.add_table("Dag", "Dag")
    t.add_column("v", header="V")
    t.add_row("a", cells={"v": 10.0})
    t.add_row("b", cells={"v": Cell(expr='Dag["a", "v"] + 1')})
    t.add_row("c", cells={"v": Cell(expr='Dag["a", "v"] + 2')})
    t.add_row("d", cells={"v": Cell(expr='Dag["b", "v"] + Dag["c", "v"]')})
    t.add_row("e", cells={"v": Cell(expr='Dag["d", "v"] * 2')})

    compiled = model.compile()

    # True full-DAG transitive_count even with recursive=False
    e_direct = compiled.precedents_of("Dag", "e", "v", recursive=False)
    assert e_direct["transitive_count"] == 4
    assert e_direct["nodes"][0]["depth"] == 1
    assert e_direct["nodes"][0]["truncation"] == "max_depth"
    assert e_direct["nodes"][0]["formula_expr"] == 'Dag["b", "v"] + Dag["c", "v"]'

    # Repeated leaf `a` reports none then already_expanded
    d_rec = compiled.precedents_of("Dag", "d", "v", recursive=True)
    assert d_rec["transitive_count"] == 3
    assert d_rec["nodes"][0]["children"][0]["truncation"] == "none"
    assert d_rec["nodes"][1]["children"][0]["truncation"] == "already_expanded"

    # Flat BFS mode with max_depth=2
    flat = compiled.precedents_of("Dag", "e", "v", max_depth=2, format="flat")
    assert flat["transitive_count"] == 4
    assert [(n["cell_id"]["row"], n["depth"], n["truncation"]) for n in flat["nodes"]] == [
        ("d", 1, "none"),
        ("b", 2, "max_depth"),
        ("c", 2, "max_depth"),
    ]
    assert all(n["children"] == [] for n in flat["nodes"])

    # Strict option validation: bool on max_depth, 0, negative, float, invalid format, conflict
    for bad_depth in (True, False, 0, -1, 1.5, "2"):
        with pytest.raises(SpecificationError):
            compiled.precedents_of("Dag", "e", "v", max_depth=cast(int, bad_depth))
    with pytest.raises(SpecificationError):
        compiled.precedents_of("Dag", "e", "v", recursive=False, max_depth=2)
    with pytest.raises(SpecificationError):
        compiled.precedents_of("Dag", "e", "v", format=cast(DependencyTraceFormat, "graph"))

    # Filter validation: unknown sheet/table -> InspectionError; bad enum/str -> SpecificationError
    with pytest.raises(InspectionError):
        compiled.diagnostics(sheets=["MissingSheet"])
    with pytest.raises(InspectionError):
        compiled.diagnostics(tables=["MissingTable"])
    with pytest.raises(InspectionError):
        compiled.check(input_tables=["MissingTable"])
    with pytest.raises(InspectionError):
        compiled.unreferenced_inputs(sheets=["MissingSheet"])
    with pytest.raises(InspectionError):
        compiled.unreferenced_inputs(tables=["MissingTable"])

    with pytest.raises(SpecificationError):
        compiled.diagnostics(codes=cast(list[DiagnosticCode], ["BAD_CODE"]))
    with pytest.raises(SpecificationError):
        compiled.diagnostics(codes=cast(list[DiagnosticCode], "RUNTIME_ERROR"))
    with pytest.raises(SpecificationError):
        compiled.diagnostics(tables=cast(list[str], "Dag"))
    with pytest.raises(SpecificationError):
        compiled.diagnostics(severity=cast(DiagnosticSeverity, "fatal"))

    # to_markdown aligns with SpecificationError; TableAuditor keeps KeyError/ValueError
    with pytest.raises(
        SpecificationError,
        match=r"Invalid detail mode 'bad_mode'\. Expected one of 'values', 'index', 'layout'\.",
    ) as exc_bad_mode:
        compiled.to_markdown(cast(ModelMarkdownDetail, "bad_mode"))
    assert isinstance(exc_bad_mode.value, F8Error)

    for bad_detail in (None, 123, True):
        with pytest.raises(SpecificationError) as exc_detail_type:
            compiled.to_markdown(cast(ModelMarkdownDetail, bad_detail))
        assert isinstance(exc_detail_type.value, F8Error)

    for bad_seq in ("Main", b"Main", bytearray(), bytearray(b"Main"), [123], 123):
        with pytest.raises(SpecificationError):
            compiled.to_markdown(sheets=cast(list[str], bad_seq))
        with pytest.raises(SpecificationError):
            compiled.to_markdown(tables=cast(list[str], bad_seq))

    for bad_flag in (1, 0, "false", None):
        with pytest.raises(SpecificationError):
            compiled.to_markdown(show_ids=cast(bool, bad_flag))

    # Generator iterables are accepted by to_markdown(sheets=..., tables=...)
    sheet_gen = cast(list[str], cast(object, (s for s in ["Main"])))
    table_gen = cast(list[str], cast(object, (t for t in ["Dag"])))
    assert compiled.to_markdown(sheets=sheet_gen) == compiled.to_markdown(sheets=["Main"])
    assert compiled.to_markdown(tables=table_gen) == compiled.to_markdown(tables=["Dag"])

    # diagnostics(roots_only=...) and bytearray() filters raise SpecificationError on both models
    recomp_dag = compiled.recompute({})
    for view in (compiled, recomp_dag):
        with pytest.raises(SpecificationError):
            view.diagnostics(codes=cast(list[DiagnosticCode], bytearray()))
        with pytest.raises(SpecificationError):
            view.diagnostics(sheets=cast(list[str], bytearray()))
        with pytest.raises(SpecificationError):
            view.diagnostics(tables=cast(list[str], bytearray()))
        with pytest.raises(SpecificationError):
            view.diagnostics(input_tables=cast(list[str], bytearray()))
        for bad_roots in (1, 0, "true", None):
            with pytest.raises(SpecificationError) as exc_roots:
                view.diagnostics(roots_only=cast(bool, bad_roots))
            assert isinstance(exc_roots.value, F8Error)

    # inspect.signature defaults remain synced with stubs
    md_sig = inspect.signature(compiled.to_markdown)
    assert md_sig.parameters["detail"].default == "values"
    assert md_sig.parameters["show_ids"].default is True
    assert inspect.signature(compiled.diagnostics).parameters["roots_only"].default is False
    assert inspect.signature(recomp_dag.diagnostics).parameters["roots_only"].default is False

    auditor = compiled.table("Dag")
    with pytest.raises(KeyError):
        auditor.value("missing_row", "v")
    with pytest.raises(ValueError):
        auditor.to_markdown(cast(TableViewMode, "bad_view"))


def test_inc3_scenario_7_targeted_static_diagnostics_recompute_and_parity() -> None:
    model = Model("AllFiveModel")
    sheet = model.add_sheet("Main")

    top = sheet.add_table("TopTbl", "Top Table")
    top.add_column("item", role="descriptor", header="Line Item")
    top.add_column("y1", header="Y1")
    top.add_column("y2", header="Y2")
    top.add_row(
        "a",
        cells={
            "item": "Very Long Operating Line Item Description",
            "y1": 10.0,
            "y2": 20.0,
        },
    )
    top.add_row("b", cells={"item": "Second Component", "y1": 30.0, "y2": 40.0})
    top.add_row(
        "sub",
        style="subtotal",
        cells={"item": "Subtotal"},
        expr='SUM(TopTbl["a".."b", @col])',
    )
    top.add_row(
        "bad_total",
        cells={"item": "Double Counted Total"},
        expr='SUM(TopTbl["a".."sub", @col])',
    )
    top.add_row(
        "ratio",
        cells={"item": "Guarded Ratio"},
        expr='IFERROR(TopTbl["a", @col] / TopTbl["b", @col], 0)',
    )
    top.add_row(
        "avg_ratio",
        cells={"item": "Average Ratio"},
        expr='AVERAGE(TopTbl["ratio", "y1".."y2"])',
    )
    top.add_row(
        "dead_row",
        expr="1 + 1",
        cells={"item": "Dead Row", "y1": 1.0, "y2": 2.0},
    )

    bottom = sheet.add_table("BottomTbl", "Bottom Table")
    bottom.add_column("y1", header="Y1")
    bottom.add_column("y2", header="Y2")
    bottom.add_row("r1", cells={"y1": 5.0, "y2": 6.0})

    compiled = model.compile()
    assert not compiled.has_errors()
    assert compiled.emit_workbook({"strict": True})[:2] == b"PK"

    expected_codes: list[DiagnosticCode] = [
        "AUTO_MIXED_COLUMN_ROLES",
        "STACKED_COLUMN_MISALIGNMENT",
        "SUBTOTAL_DOUBLE_COUNT",
        "IFERROR_ZERO_IN_DISTRIBUTION",
        "DEAD_VECTOR_EXPR",
    ]
    report = compiled.check()
    assert report.status == "warnings"
    assert report.error_count == 0
    assert report.root_error_count == 0
    assert report.warning_count == 7
    assert [item["code"] for item in report.items] == expected_codes
    assert [item["severity"] for item in report.items] == ["warning"] * 5
    assert [item["count"] for item in report.items] == [1, 1, 2, 2, 1]
    assert [item["affected_targets"] for item in report.items] == [
        ["Main"],
        ["BottomTbl"],
        ['TopTbl["bad_total", "y1"]', 'TopTbl["bad_total", "y2"]'],
        ['TopTbl["avg_ratio", "y1"]', 'TopTbl["avg_ratio", "y2"]'],
        ["TopTbl"],
    ]

    summary = compiled.summary()
    assert summary["error_count"] == 0
    assert summary["warning_count"] == 7
    assert summary["diagnostics_by_code"] == {
        "AUTO_MIXED_COLUMN_ROLES": 1,
        "STACKED_COLUMN_MISALIGNMENT": 1,
        "SUBTOTAL_DOUBLE_COUNT": 2,
        "IFERROR_ZERO_IN_DISTRIBUTION": 2,
        "DEAD_VECTOR_EXPR": 1,
    }

    for code in expected_codes:
        filtered = compiled.diagnostics(codes=[code])
        assert len(filtered) == summary["diagnostics_by_code"][code]
        assert all(d["code"] == code and d["severity"] == "warning" for d in filtered)

    # Chained RecomputedModel mirrors all 5 warning codes identically
    recomp1 = compiled.recompute({("TopTbl", "a", "y1"): 99.0})
    recomp2 = recomp1.recompute({("TopTbl", "b", "y2"): 88.0})
    assert not recomp2.has_errors()
    assert recomp2.check() == report
    assert recomp2.diagnostics() == compiled.diagnostics()

    expected_layout_md = (
        "# AllFiveModel\n"
        "Sheets: 1 | Tables: 2 | Cells: 23 (8 inputs, 8 formulas, 7 descriptors, 0 empty)"
        " | Errors: 0 | Warnings: 7\n"
        "\n"
        "## Diagnostics\n"
        "\n"
        "- [warning] `AUTO_MIXED_COLUMN_ROLES` sheet `Main`:"
        " Column B mixes descriptor (TopTbl.item) and measure (BottomTbl.y1) roles,"
        " inflating width to 41.00 (measure-only 12.00)\n"
        "- [warning] `STACKED_COLUMN_MISALIGNMENT` `BottomTbl` (sheet `Main`):"
        " Shared measure columns misaligned with stacked table 'TopTbl':"
        " y1 (B != C), y2 (C != D)\n"
        "\n"
        "## Sheet: Main\n"
        "Layout: auto | Bounds: B2:D17 (16r x 3c, w:65)\n"
        "Columns: A:2, B:41, C..D:12\n"
        "\n"
        "- Band 1 (R2:R11, 10r x cols B..D, w:65):\n"
        "  - `TopTbl` [B2:D11] 10r x 3c (w:65) | hdr:R4 body:R5:R11"
        " | cols: desc B(1c), measure C..D(2c)\n"
        "- Band 2 (R14:R17, 4r x cols B..C, w:53, gap:2r, right_empty:D (1c, w:12)):\n"
        "  - `BottomTbl` [B14:C17] 4r x 2c (w:53) | title->D (+1 empty) hdr:R16 body:R17"
        " | cols: measure B..C(2c)\n"
    )
    assert compiled.to_markdown("layout") == expected_layout_md


def test_basis_points_rounded_zero_diagnostic_and_recompute() -> None:
    model = Model("BpsWarningModel")
    assump = model.add_sheet("Assumptions")
    rates = assump.add_table("Rates", "Rate Inputs")
    rates.add_column("item", role="descriptor", header="Input")
    rates.add_column("v", header="Value")
    rates.add_row("r_hi", cells={"item": "High rate", "v": 0.055})
    rates.add_row("r_lo", cells={"item": "Low rate", "v": 0.0495})
    rates.add_row("p1", cells={"item": "Point one", "v": 0.1})
    rates.add_row("p2", cells={"item": "Point two", "v": 0.2})
    rates.add_row("p3", cells={"item": "Point three", "v": 0.3})
    rates.add_row("bps_scale", cells={"item": "Bps scale", "v": 10_000.0})

    sheet = model.add_sheet("Curve")
    tbl = sheet.add_table("Spreads", "Credit Spreads")
    tbl.add_column("item", role="descriptor", header="Metric")
    tbl.add_column("val", header="Spread", format="basis_points")
    tbl.add_row("ok_bps", cells={"item": "Scaled", "val": 55.0})
    tbl.add_row("decimal_input", cells={"item": "Unscaled decimal", "val": 0.005506})
    tbl.add_row(
        "decimal_formula",
        cells={
            "item": "Unscaled diff",
            "val": {"expr": 'Rates["r_hi", "v"] - Rates["r_lo", "v"]'},
        },
    )
    tbl.add_row("dec1_clean", decimals=1, cells={"item": "Quarter bp", "val": 0.25})
    tbl.add_row("dec1_warn", decimals=1, cells={"item": "Sub-tenth bp", "val": 0.005506})
    tbl.add_row(
        "fp_noise",
        cells={
            "item": "Float dust",
            "val": {
                "expr": '(Rates["p1", "v"] + Rates["p2", "v"] - Rates["p3", "v"])'
                ' * Rates["bps_scale", "v"]'
            },
        },
    )
    tbl.add_row("exact_zero", cells={"item": "Zero", "val": 0.0})

    compiled = model.compile()
    assert not compiled.has_errors()
    assert compiled.emit_workbook({"strict": True})[:2] == b"PK"

    report = compiled.check()
    assert report.status == "warnings"
    assert report.error_count == 0
    assert report.warning_count == 3
    assert len(report.items) == 1
    assert report.items[0]["code"] == "BASIS_POINTS_ROUNDED_ZERO"
    assert report.items[0]["severity"] == "warning"
    assert report.items[0]["count"] == 3
    assert report.items[0]["affected_targets"] == [
        'Spreads["decimal_input", "val"]',
        'Spreads["decimal_formula", "val"]',
        'Spreads["dec1_warn", "val"]',
    ]
    assert 'model.diagnostics(codes=["BASIS_POINTS_ROUNDED_ZERO"])' in report.to_markdown()

    summary = compiled.summary()
    assert summary["warning_count"] == 3
    assert summary["diagnostics_by_code"] == {"BASIS_POINTS_ROUNDED_ZERO": 3}

    diags = compiled.diagnostics(codes=["BASIS_POINTS_ROUNDED_ZERO"])
    assert len(diags) == 3
    assert 'rounds to "0 bps"' in diags[0]["message"]
    assert "increase decimals" in diags[0]["message"]
    assert 'rounds to "0.0 bps"' in diags[2]["message"]

    # Recompute clears warnings when fixed to bps scale and flags newly unscaled overrides
    recomp = compiled.recompute(
        {
            ("Spreads", "decimal_input", "val"): 55.06,
            ("Spreads", "decimal_formula", "val"): 55.0,
            ("Spreads", "dec1_warn", "val"): 55.1,
            ("Spreads", "ok_bps", "val"): 0.018,
        }
    )
    assert not recomp.has_errors()
    recomp_report = recomp.check()
    assert recomp_report.status == "warnings"
    assert recomp_report.warning_count == 1
    assert recomp_report.items[0]["code"] == "BASIS_POINTS_ROUNDED_ZERO"
    assert recomp_report.items[0]["affected_targets"] == ['Spreads["ok_bps", "val"]']

    recomp_clean = recomp.recompute({("Spreads", "ok_bps", "val"): 180.0})
    assert recomp_clean.check().status == "clean"
    assert recomp_clean.check().warning_count == 0
    assert compiled.check().warning_count == 3


def test_formula_hardcoded_literal_cross_stack_parity() -> None:
    code: DiagnosticCode = "FORMULA_HARDCODED_LITERAL"

    # 1. Exempt math, exempt API slots, literal cells, and string/boolean literals emit 0 warnings
    clean_model = Model("CleanHardcodedPy")
    clean_sheet = clean_model.add_sheet("Main")
    inp = clean_sheet.add_table("Inputs", "Inputs")
    inp.add_column("v", header="V")
    inp.add_column("c2", header="C2")
    inp.add_column("c3", header="C3")
    inp.add_row("x", cells={"v": 100.0, "c2": 10.0, "c3": 100.0})
    inp.add_row("y", cells={"v": 50.0, "c2": 20.0, "c3": 200.0})
    inp.add_row("z", cells={"v": 1.96, "c2": 30.0, "c3": 300.0})
    inp.add_row("g", cells={"v": 0.05, "c2": 0.0, "c3": 0.0})
    inp.add_row("n", cells={"v": 10.0, "c2": 0.0, "c3": 0.0})
    inp.add_row("pv", cells={"v": -1000.0, "c2": 0.0, "c3": 0.0})
    inp.add_row("pmt", cells={"v": 120.0, "c2": 0.0, "c3": 0.0})
    inp.add_row("k", cells={"v": 20.0, "c2": 0.0, "c3": 0.0})
    inp.add_row("cond", cells={"v": True, "c2": 0.0, "c3": 0.0})
    inp.add_row("d1", cells={"v": Cell(expr="DATE(2024, 1, 1)"), "c2": 0.0, "c3": 0.0})
    inp.add_row("d2", cells={"v": Cell(expr="DATE(2025, 12, 31)"), "c2": 0.0, "c3": 0.0})

    ok = clean_sheet.add_table("CleanFormulas", "Clean Formulas")
    ok.add_column("v", header="V")
    ok.add_row("one_plus_g", cells={"v": Cell(expr='1 + Inputs["g", "v"]')})
    ok.add_row("midpoint", cells={"v": Cell(expr='(Inputs["x", "v"] + Inputs["y", "v"]) / 2')})
    ok.add_row("sqrt_pow", cells={"v": Cell(expr='Inputs["x", "v"] ^ (1 / 2)')})
    ok.add_row("inv_sq", cells={"v": Cell(expr='Inputs["y", "v"] ^ -2')})
    ok.add_row("double_neg_one", cells={"v": Cell(expr="--1")})
    ok.add_row("neg_zero", cells={"v": Cell(expr='Inputs["x", "v"] + -0.0')})
    ok.add_row("round_pos", cells={"v": Cell(expr='ROUND(Inputs["x", "v"], 3)')})
    ok.add_row("round_neg", cells={"v": Cell(expr='ROUND(Inputs["x", "v"], -3)')})
    ok.add_row(
        "pmt_omit",
        cells={"v": Cell(expr='PMT(Inputs["g", "v"], Inputs["n", "v"], Inputs["pv", "v"], _, 1)')},
    )
    ok.add_row(
        "rate_omit_guess",
        cells={
            "v": Cell(
                expr='RATE(Inputs["n", "v"], Inputs["pmt", "v"], Inputs["pv", "v"], _, _, 0.05)'
            )
        },
    )
    ok.add_row(
        "yearfrac_basis3",
        cells={"v": Cell(expr='YEARFRAC(Inputs["d1", "v"], Inputs["d2", "v"], 3)')},
    )
    ok.add_row(
        "xlookup_omit",
        cells={
            "v": Cell(
                expr=(
                    'XLOOKUP(Inputs["k", "v"], Inputs["x".."z", "c2"],'
                    ' Inputs["x".."z", "c3"], _, -1)'
                )
            )
        },
    )
    ok.add_row("index_3", cells={"v": Cell(expr='INDEX(Inputs["x".."z", "c3"], 3)')})
    ok.add_row("pct_75", cells={"v": Cell(expr='PERCENTILE.INC(Inputs["x".."z", "c3"], 0.75)')})
    ok.add_row("eomonth_0", cells={"v": Cell(expr='EOMONTH(Inputs["d1", "v"], 0)')})
    ok.add_row("edate_1", cells={"v": Cell(expr='EDATE(Inputs["d1", "v"], 1)')})
    ok.add_row("str_lit", cells={"v": Cell(expr='IF(Inputs["cond", "v"], "NM", "N/A")')})
    ok.add_row("bool_lit", cells={"v": Cell(expr='NORM.S.DIST(Inputs["z", "v"], TRUE)')})

    clean_compiled = clean_model.compile()
    assert clean_compiled.check().status == "clean"
    assert clean_compiled.diagnostics(codes=[code]) == []

    # 2. Flagged constants, assumptions, unary negatives, dedup, nested exempt-slot subexpressions,
    #    multi-table check() grouping, summary(), layout omission, strict emission, and recompute()
    warn_model = Model("FlaggedHardcodedPy")
    warn_sheet = warn_model.add_sheet("Main")

    t1 = warn_sheet.add_table("T1", "Constants & Assumptions")
    t1.add_column("v", header="V")
    t1.add_row("x", cells={"v": 100.0})
    t1.add_row("y", cells={"v": 50.0})
    t1.add_row("rev", cells={"v": 600_000.0})
    t1.add_row("d", cells={"v": Cell(expr="DATE(2025, 1, 15)")})
    t1.add_row("unit_conv", cells={"v": Cell(expr='T1["x", @col] * 2.47105')})
    t1.add_row("unary_neg", cells={"v": Cell(expr='T1["x", @col] * -0.21')})
    t1.add_row(
        "dedup_tax",
        cells={"v": Cell(expr='T1["x", @col] * 0.21 + T1["y", @col] * 0.21')},
    )
    t1.add_row("half_assump", cells={"v": Cell(expr='T1["x", @col] * 0.5')})

    t2 = warn_sheet.add_table("T2", "Nested & Non-Exempt Slots")
    t2.add_column("v", header="V")
    t2.add_row("date_nested", cells={"v": Cell(expr='DATE(YEAR(T1["d", @col]) + 5, 12, 31)')})
    t2.add_row(
        "index_nested",
        cells={"v": Cell(expr='INDEX(T1["x".."rev", @col], IF(T1["rev", @col] > 500000, 1, 2))')},
    )
    t2.add_row("round_nested", cells={"v": Cell(expr='ROUND(T1["x", @col] * 1.05, 3)')})
    t2.add_row("edate_12", cells={"v": Cell(expr='EDATE(T1["d", @col], 12)')})
    t2.add_row("norm_inv", cells={"v": Cell(expr="NORM.S.INV(0.95)")})

    compiled = warn_model.compile()
    assert not compiled.has_errors()
    assert compiled.emit_workbook({"strict": True})[:2] == b"PK"

    diags = compiled.diagnostics(codes=[code])
    assert [(d["table"], d["coordinate"]["row"] if d["coordinate"] else None) for d in diags] == [
        ("T1", "unit_conv"),
        ("T1", "unary_neg"),
        ("T1", "dedup_tax"),
        ("T1", "half_assump"),
        ("T2", "date_nested"),
        ("T2", "index_nested"),
        ("T2", "round_nested"),
        ("T2", "edate_12"),
        ("T2", "norm_inv"),
    ]
    assert "2.47105" in diags[0]["message"]
    assert ": -0.21;" in diags[1]["message"]
    assert ": 0.21;" in diags[2]["message"]
    assert ": 0.5;" in diags[3]["message"]
    assert ": 5;" in diags[4]["message"]
    assert ": 500000;" in diags[5]["message"]
    assert ": 1.05;" in diags[6]["message"]
    assert ": 12;" in diags[7]["message"]
    assert ": 0.95;" in diags[8]["message"]

    report = compiled.check()
    assert report.status == "warnings"
    assert report.error_count == 0
    assert report.warning_count == 9
    assert len(report.items) == 1
    item = report.items[0]
    assert item["code"] == code
    assert item["severity"] == "warning"
    assert item["count"] == 9
    assert item["root_count"] is None
    assert item["truncated_count"] == 4
    assert item["affected_targets"] == [
        'T1["unit_conv", "v"]',
        'T1["unary_neg", "v"]',
        'T1["dedup_tax", "v"]',
        'T2["date_nested", "v"]',
        'T2["index_nested", "v"]',
    ]
    assert item["next_action"] == {
        "kind": "diagnostics",
        "codes": [code],
        "severity": None,
        "roots_only": False,
        "sheets": [],
        "tables": [],
    }
    assert 'model.diagnostics(codes=["FORMULA_HARDCODED_LITERAL"])' in report.to_markdown()
    assert "(+4 more)" in report.to_markdown()

    summary = compiled.summary()
    assert summary["warning_count"] == 9
    assert summary["diagnostics_by_code"] == {code: 9}

    layout_md = compiled.to_markdown("layout")
    assert "| Errors: 0 | Warnings: 9\n" in layout_md
    assert "FORMULA_HARDCODED_LITERAL" not in layout_md

    recomp = compiled.recompute({("T1", "x", "v"): 250.0})
    assert not recomp.has_errors()
    assert recomp.check() == report
    assert recomp.diagnostics(codes=[code]) == diags


def test_check_report_copy_deepcopy_and_pickle_protocols() -> None:
    model = Model("CopyPickleReport")
    sheet = model.add_sheet("Main")
    tbl = sheet.add_table("T", "T")
    tbl.add_column("c1", header="C1")
    tbl.add_row("err", cells={"c1": Cell(expr="1 / 0")})
    tbl.add_row("prop", cells={"c1": Cell(expr='T["err", @col] + 1')})

    report = model.compile().check()
    assert report.status == "errors"
    expected_dict = report.to_dict()
    expected_md = report.to_markdown()

    def _assert_report_clone(clone: CheckReport) -> None:
        assert isinstance(clone, CheckReport)
        assert clone is not report
        assert clone == report
        assert clone.to_dict() == expected_dict
        assert clone.to_markdown() == expected_md
        attr_name = "status"
        with pytest.raises(AttributeError):
            setattr(clone, attr_name, "clean")
        with pytest.raises(AttributeError):
            delattr(clone, attr_name)

    _assert_report_clone(copy.copy(report))
    _assert_report_clone(copy.deepcopy(report))

    aliased = copy.deepcopy([report, report])
    assert len(aliased) == 2
    assert aliased[0] is aliased[1]
    _assert_report_clone(aliased[0])

    for protocol in range(pickle.HIGHEST_PROTOCOL + 1):
        restored = pickle.loads(pickle.dumps(report, protocol=protocol))
        _assert_report_clone(restored)


def test_check_report_and_model_markdown_code_span_fencing_and_newlines() -> None:
    model = Model("BacktickAndNewline")
    s1 = model.add_sheet("P&L `24")
    t1 = s1.add_table(
        "T1",
        "Backtick Table",
        subtitle=(
            "Intentionally very long subtitle to trigger SUBTITLE_OVERFLOW on a backtick sheet"
        ),
    )
    t1.add_column("item", role="descriptor", header="Item")
    t1.add_column("c\r\n1", role="measure", header="C1")
    t1.add_column(" c2 ", role="measure", header="C2")
    t1.add_row(
        "rev\n1",
        cells={
            "item": "Err",
            "c\r\n1": Cell(expr='IF("`" = "`", 1 / 0, 0)'),
            " c2 ": 1.0,
        },
    )
    t1.add_row("a``b", style="total", cells={"item": "Double", "c\r\n1": 2.0, " c2 ": 3.0})

    s2 = model.add_sheet("`24")
    t2 = s2.add_table(
        "T2",
        "Edge Sheet",
        subtitle=(
            "Another intentionally very long subtitle to trigger SUBTITLE_OVERFLOW "
            "on edge backtick sheet"
        ),
    )
    t2.add_column("v", header="V")
    t2.add_row(" rev ", cells={"v": 1.0})

    for sheet_name, table_id in (("`tick`", "T3"), (" Pad ", "T4")):
        wide_sheet = model.add_sheet(
            sheet_name,
            print=PrintSetup(paper_size="letter", orientation="portrait", fit="fit_width"),
        )
        wide_tbl = wide_sheet.add_table(table_id, table_id)
        for c in range(1, 21):
            wide_tbl.add_column(f"c{c}", header=f"Col{c}")
        wide_tbl.add_row("r1", cells={f"c{c}": float(c) for c in range(1, 21)})

    compiled = model.compile()
    report = compiled.check()
    rt_item = next(item for item in report.items if item["code"] == "RUNTIME_ERROR")
    assert rt_item["affected_targets"] == ['T1["rev\n1", "c\r\n1"]']

    print_item = next(item for item in report.items if item["code"] == "PRINT_LOW_SCALE")
    assert print_item["affected_targets"] == ["`tick`", " Pad "]

    report_md = report.to_markdown()
    report_lines = report_md.splitlines()
    assert len(report_lines) == 5
    assert '`T1["rev 1", "c 1"]`' in report_lines[2]
    assert report_lines[3] == (
        "- [warning] `PRINT_LOW_SCALE` x2: `` `tick` ``, `  Pad  ` | "
        'next: ``model.to_markdown("layout", sheets=["`tick`", " Pad "])``'
    )
    assert 'next: ``model.to_markdown("layout", sheets=["P&L `24", "`24"])``' in report_lines[4]

    values_md = compiled.to_markdown("values")
    assert (
        '- `T1["rev 1", "c 1"]` (``\'P&L `24\'!C6``): `#DIV/0!` (``=IF("`"="`",1/0,0)``)'
        in values_md
    )

    index_md = compiled.to_markdown("index")
    assert "`c 1` (C1), `  c2  ` (C2)" in index_md
    assert "- **```a``b```**: Double (total)" in index_md
    assert "- `  rev  `" in index_md

    layout_md = compiled.to_markdown("layout")
    assert "- [warning] `SUBTITLE_OVERFLOW` `T1` (sheet ``P&L `24``):" in layout_md
    assert "- [warning] `SUBTITLE_OVERFLOW` `T2` (sheet `` `24 ``):" in layout_md

    # CheckReport is factory-only: direct user construction fails with TypeError
    report_ctor = cast(Callable[..., object], CheckReport)
    with pytest.raises(TypeError, match="cannot be instantiated directly"):
        report_ctor()
    with pytest.raises(TypeError, match="cannot be instantiated directly"):
        report_ctor(report.to_dict())
