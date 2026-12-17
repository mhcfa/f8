"""End-to-end and eager validation tests for value-based conditional formatting in Python."""

from __future__ import annotations

import copy
import io
import zipfile
from collections.abc import Callable
from typing import cast

import f8
import pytest
from f8 import (
    Cell,
    F8Error,
    Model,
    SpecificationError,
    cf,
    default_theme,
)
from f8.types import (
    ConditionalFormatRuleInput,
    ProjectManifestDict,
    ScaleAnchorDict,
    TableSpecDict,
)


def _read_xlsx_entry(xlsx_bytes: bytes, entry: str) -> str:
    with zipfile.ZipFile(io.BytesIO(xlsx_bytes)) as zf:
        return zf.read(entry).decode("utf-8")


def _extract_dxfs(styles_xml: str) -> list[str]:
    start = styles_xml.index("<dxfs")
    end = styles_xml.index("</dxfs>", start) + len("</dxfs>")
    block = styles_xml[start:end]
    out: list[str] = []
    pos = 0
    while True:
        idx = block.find("<dxf>", pos)
        if idx == -1:
            break
        close = block.index("</dxf>", idx) + len("</dxf>")
        out.append(block[idx:close])
        pos = close
    return out


def test_scenario_1_stacked_cell_compare_priority_stop_if_true_and_modes() -> None:
    model = Model("Covenants")
    t = model.add_sheet("Main").add_table("Covenants", "Debt Covenants")
    t.add_column("metric", role="descriptor", header="Metric")
    t.add_column("y1", header="2024E", format="multiple")
    t.add_column("y2", header="2025E", format="multiple")
    t.add_column("y3", header="2026E", format="multiple")

    t.add_row(
        "dscr",
        cells={"metric": "DSCR", "y1": 1.05, "y2": 1.22, "y3": 1.50},
        style="total",
    )

    # cols=None defaults to all currently declared measure columns (y1, y2, y3)
    t.add_conditional_format(
        "dscr",
        cf.cell_is("less_than", 1.15, tone="negative", mode="fill_only", stop_if_true=True),
    )
    t.add_conditional_format(
        "dscr",
        cf.cell_is("less_than", 1.30, tone="warning", stop_if_true=True),
    )
    t.add_conditional_format(
        "dscr",
        cf.cell_is("greater_than_or_equal", 1.30, tone="positive", mode="text_only"),
    )

    compiled = model.compile()
    xlsx = compiled.emit_workbook()
    sheet_xml = _read_xlsx_entry(xlsx, "xl/worksheets/sheet1.xml")
    styles_xml = _read_xlsx_entry(xlsx, "xl/styles.xml")

    r1 = (
        '<cfRule type="cellIs" dxfId="0" priority="1" stopIfTrue="1" '
        'operator="lessThan"><formula>1.15</formula></cfRule>'
    )
    r2 = (
        '<cfRule type="cellIs" dxfId="1" priority="2" stopIfTrue="1" '
        'operator="lessThan"><formula>1.3</formula></cfRule>'
    )
    r3 = (
        '<cfRule type="cellIs" dxfId="2" priority="3" '
        'operator="greaterThanOrEqual"><formula>1.3</formula></cfRule>'
    )
    assert sheet_xml.index(r1) < sheet_xml.index(r2) < sheet_xml.index(r3)

    dxfs = _extract_dxfs(styles_xml)
    assert len(dxfs) == 3
    assert '<bgColor rgb="FFFEE2E2"/>' in dxfs[0]
    assert "<font>" not in dxfs[0]
    assert '<color rgb="FF92400E"/>' in dxfs[1]
    assert '<bgColor rgb="FFFEF3C7"/>' in dxfs[1]
    assert '<color rgb="FF166534"/>' in dxfs[2]
    assert "<fill>" not in dxfs[2]
    for dxf in dxfs:
        assert "<b/>" not in dxf
        assert "<border" not in dxf
        assert "<numFmt" not in dxf


def test_scenario_2_exact_text_quoting_and_na_tolerance() -> None:
    model = Model("StatusFlags")
    t = model.add_sheet("Main").add_table("Flags", "Status Flags")
    t.add_column("item", role="descriptor", header="Item")
    t.add_column("status", header="Status")
    t.add_column("metric", header="Metric")

    t.add_row("r1", cells={"item": "A", "status": "OK", "metric": 1.5})
    t.add_row("r2", cells={"item": "B", "status": "FAIL", "metric": Cell(expr="NA()")})
    t.add_row("r3", cells={"item": "C", "status": "", "metric": 2.0})
    t.add_row("r4", cells={"item": "D", "status": '"quoted"', "metric": 2.5})
    t.add_row("r5", cells={"item": "E", "status": "123", "metric": 3.0})

    rows = slice("r1", "r5")
    t.add_conditional_format(rows, cf.cell_is("equal", "FAIL", tone="negative"), cols="status")
    t.add_conditional_format(rows, cf.cell_is("equal", "", tone="neutral"), cols="status")
    t.add_conditional_format(rows, cf.cell_is("equal", '"quoted"', tone="warning"), cols="status")
    t.add_conditional_format(rows, cf.cell_is("not_equal", "123", tone="positive"), cols="status")
    t.add_conditional_format(rows, cf.cell_is("greater_than", 2.0, tone="positive"), cols="metric")

    compiled = model.compile()
    sheet_xml = _read_xlsx_entry(compiled.emit_workbook(), "xl/worksheets/sheet1.xml")

    assert '<formula>"FAIL"</formula>' in sheet_xml
    assert '<formula>""</formula>' in sheet_xml
    assert '<formula>"""quoted"""</formula>' in sheet_xml
    assert '<formula>"123"</formula>' in sheet_xml
    assert "<formula>2</formula>" in sheet_xml


def test_scenario_3_color_scales_grid_spanned_descriptor_and_huge_python_int() -> None:
    model = Model("Sensitivity")
    sheet = model.add_sheet("Grid", layout="grid", col_width=12.0)
    t = sheet.add_table("Matrix", "IRR Sensitivity")
    t.add_column("row_label", role="descriptor", header="WACC")
    t.add_column("c1", header="8x")
    t.add_column("c2", header="9x")
    t.add_column_gutter()
    t.add_column("mid_note", role="descriptor", header="Notes")
    t.add_column("c3", header="10x")
    t.add_column("c4", header="11x")

    long_note = "Extended narrative forcing multi-column descriptor overflow span"
    t.add_row(
        "r1",
        cells={
            "row_label": "7%",
            "c1": 10.0,
            "c2": 12.0,
            "mid_note": long_note,
            "c3": 14.0,
            "c4": 16.0,
        },
    )
    t.add_section_header("Downside")
    t.add_row(
        "r2",
        cells={"row_label": "9%", "c1": 6.0, "c2": 8.0, "mid_note": "Low", "c3": 10.0, "c4": None},
    )

    t.add_conditional_format(
        ["r2", "r1"],
        cf.color_scale(
            "diverging",
            direction="low_is_good",
            min=cf.lowest(),
            mid=cf.number(-0.0),
            max=cf.highest(),
        ),
        cols=["c4", "c1", "c3", "c2"],
    )
    t.add_conditional_format(
        ["r1", "r2"],
        cf.color_scale(
            "sequential",
            min=cf.percentile(10),
            max=cf.percentile(90),
        ),
        cols=["c1", "c2", "c3", "c4"],
    )
    # Huge Python int (> u64::MAX) must serialize cleanly as float without Serde u128 rejection
    t.add_conditional_format(
        "r1",
        cf.cell_is("less_than", 10**25, tone="positive"),
        cols="c1",
    )
    t.add_conditional_format(
        "r1",
        cf.cell_is("greater_than", 1e-20, tone="neutral"),
        cols="c2",
    )

    compiled = model.compile()
    sheet_xml = _read_xlsx_entry(compiled.emit_workbook(), "xl/worksheets/sheet1.xml")

    auditor = compiled.table("Matrix")
    c1_r1 = auditor.address("r1", "c1")
    c2_r1 = auditor.address("r1", "c2")
    c3_r1 = auditor.address("r1", "c3")
    c4_r1 = auditor.address("r1", "c4")
    c1_r2 = auditor.address("r2", "c1")
    c2_r2 = auditor.address("r2", "c2")
    c3_r2 = auditor.address("r2", "c3")
    c4_r2 = auditor.address("r2", "c4")

    expected_sqref = f"{c1_r1}:{c2_r1} {c3_r1}:{c4_r1} {c1_r2}:{c2_r2} {c3_r2}:{c4_r2}"
    assert f'<conditionalFormatting sqref="{expected_sqref}">' in sheet_xml
    assert '<cfvo type="num" val="0"/>' in sheet_xml
    assert '<color rgb="FFBBF7D0"/><color rgb="FFFFFFFF"/><color rgb="FFFECACA"/>' in sheet_xml
    assert '<cfvo type="percentile" val="10"/><cfvo type="percentile" val="90"/>' in sheet_xml
    assert "<formula>1E25</formula>" in sheet_xml
    assert "<formula>1E-20</formula>" in sheet_xml


def test_scenario_4_theme_default_legacy_and_custom_override() -> None:
    theme = default_theme()
    assert "conditional_formats" in theme
    cf_tokens = cast(dict[str, object], theme["conditional_formats"])
    assert cf_tokens["diverging_high"] == "#BBF7D0"
    assert cf_tokens["negative"] == {"fill": "#FEE2E2", "text": "#991B1B"}

    # Legacy theme without conditional_formats
    legacy_theme = copy.deepcopy(theme)
    del legacy_theme["conditional_formats"]
    legacy_model = Model("Legacy", theme=legacy_theme)
    t_legacy = legacy_model.add_sheet("Main").add_table("T", "T")
    t_legacy.add_column("v", header="V")
    t_legacy.add_row("r1", cells={"v": 1.0})
    t_legacy.add_conditional_format("r1", cf.cell_is("less_than", 2.0, tone="negative"))
    legacy_styles = _read_xlsx_entry(legacy_model.compile().emit_workbook(), "xl/styles.xml")
    assert '<bgColor rgb="FFFEE2E2"/>' in legacy_styles

    # Custom theme overriding negative and diverging_high
    custom_theme = copy.deepcopy(theme)
    custom_cf = cast(dict[str, object], custom_theme["conditional_formats"])
    custom_cf["negative"] = {"fill": "#102030", "text": "#405060"}
    custom_cf["diverging_high"] = "#708090"

    custom_model = Model("Custom", theme=custom_theme)
    t_custom = custom_model.add_sheet("Main").add_table("T", "T")
    t_custom.add_column("v", header="V")
    t_custom.add_row("r1", cells={"v": 1.0})
    t_custom.add_conditional_format("r1", cf.cell_is("less_than", 2.0, tone="negative"))
    t_custom.add_conditional_format("r1", cf.color_scale("diverging"))
    custom_xlsx = custom_model.compile().emit_workbook()
    assert '<bgColor rgb="FF102030"/>' in _read_xlsx_entry(custom_xlsx, "xl/styles.xml")
    assert '<color rgb="FF405060"/>' in _read_xlsx_entry(custom_xlsx, "xl/styles.xml")
    assert '<color rgb="FF708090"/>' in _read_xlsx_entry(custom_xlsx, "xl/worksheets/sheet1.xml")


def test_scenario_5_eager_sdk_validation_and_core_error_passthrough() -> None:
    # 1. Bool rejected eagerly on cf.cell_is, cf.number, cf.percentile
    with pytest.raises(TypeError):
        cf.cell_is("equal", True, tone="positive")
    with pytest.raises(TypeError):
        cf.number(False)
    with pytest.raises(TypeError):
        cf.percentile(True)

    # 2. Raw numeric anchors rejected in cf.color_scale
    with pytest.raises(TypeError):
        cf.color_scale("diverging", min=cast(ScaleAnchorDict, 0.0))
    with pytest.raises(TypeError):
        cf.color_scale("diverging", mid=cast(ScaleAnchorDict, 50))
    with pytest.raises(TypeError):
        cf.color_scale("sequential", max=cast(ScaleAnchorDict, 100.0))

    # 3. Sequential rejects mid; slot rules; inverted bounds (including mixed); text limits & ops
    color_scale_dyn = cast(Callable[..., object], cf.color_scale)
    with pytest.raises(ValueError, match="mid"):
        color_scale_dyn("sequential", mid=cf.percentile(50))
    with pytest.raises(ValueError):
        cf.color_scale("diverging", min=cf.highest())
    with pytest.raises(ValueError):
        cf.color_scale("diverging", mid=cf.lowest())
    with pytest.raises(ValueError):
        cf.color_scale("diverging", max=cf.lowest())
    with pytest.raises(ValueError):
        cf.color_scale(
            "diverging",
            min=cf.number(10),
            mid=cf.percentile(50),
            max=cf.number(5),
        )
    with pytest.raises(ValueError):
        cf.cell_is("greater_than", "ABC", tone="positive")
    with pytest.raises(ValueError):
        cf.cell_is("equal", "\U0001f600" * 128, tone="positive")
    with pytest.raises(ValueError):
        cf.percentile(101)
    with pytest.raises(ValueError):
        cf.number(float("nan"))

    # 4. Table.add_conditional_format eager checks
    model = Model("Validation")
    t_no_measure = model.add_sheet("EmptyM").add_table("NoM", "No Measure")
    t_no_measure.add_column("desc", role="descriptor", header="Desc")
    t_no_measure.add_row("r1", cells={"desc": "Hello"})
    with pytest.raises(ValueError, match="no measure columns"):
        t_no_measure.add_conditional_format("r1", cf.cell_is("equal", 1.0, tone="positive"))

    t = model.add_sheet("Main").add_table("T", "T")
    t.add_column("desc", role="descriptor", header="Desc")
    t.add_column("c1", header="C1")
    t.add_column("c2", header="C2")
    t.add_row("r1", cells={"desc": "Row 1", "c1": 1.0, "c2": "text"})
    t.add_row("r2", cells={"desc": "Row 2", "c1": None, "c2": 2.0})

    # Duplicate row/col IDs
    with pytest.raises(ValueError, match="Duplicate row"):
        t.add_conditional_format(["r1", "r1"], cf.cell_is("equal", 1.0, tone="positive"))
    with pytest.raises(ValueError, match="Duplicate column"):
        t.add_conditional_format("r1", cf.cell_is("equal", 1.0, tone="positive"), cols=["c1", "c1"])

    # Descriptor column rejected (direct & slice)
    with pytest.raises(ValueError, match="descriptor"):
        t.add_conditional_format("r1", cf.cell_is("equal", "Row 1", tone="positive"), cols="desc")
    with pytest.raises(ValueError, match="descriptor"):
        t.add_conditional_format("r1", cf.color_scale("sequential"), cols=slice("desc", "c1"))

    # Unknown keys on dict rules / styles / thresholds / anchors (including unit anchor lowest)
    bad_rules: list[object] = [
        {
            "kind": "cell_compare",
            "op": "equal",
            "value": {"kind": "number", "value": 1.0},
            "style": {"tone": "positive"},
            "extra": True,
        },
        {
            "kind": "cell_compare",
            "op": "equal",
            "value": {"kind": "number", "value": 1.0, "extra": 1},
            "style": {"tone": "positive"},
        },
        {
            "kind": "cell_compare",
            "op": "equal",
            "value": {"kind": "number", "value": 1.0},
            "style": {"tone": "positive", "bold": True},
        },
        {
            "kind": "two_color_scale",
            "min": {"kind": "lowest", "value": 5},
            "max": {"kind": "highest"},
        },
        {
            "kind": "two_color_scale",
            "min": {"kind": "lowest"},
            "max": {"kind": "highest"},
            "stop_if_true": True,
        },
    ]
    for bad_rule in bad_rules:
        with pytest.raises(ValueError):
            t.add_conditional_format("r1", cast(ConditionalFormatRuleInput, bad_rule), cols="c1")

    # 5. Core error pass-through via raw f8.compile: Pass 1 SpecificationError & post-Pass-4 F8Error
    manifest: ProjectManifestDict = {
        "model_name": "RawErrors",
        "sheets": [{"name": "Main", "bands": [{"lanes": [{"tables": ["RawT"]}]}]}],
    }

    # Pass 1: unknown field on unit ScaleAnchor {"kind": "lowest", "value": 5}
    raw_bad_anchor = {
        "id": "RawT",
        "title": "RawT",
        "columns": [{"kind": "data", "id": "c1", "headers": ["C1"]}],
        "rows": [{"kind": "data", "id": "r1", "cells": {"c1": 1.0}}],
        "conditional_formats": [
            {
                "rows": ["r1"],
                "cols": ["c1"],
                "rule": {
                    "kind": "two_color_scale",
                    "min": {"kind": "lowest", "value": 5},
                    "max": {"kind": "highest"},
                },
            }
        ],
    }
    with pytest.raises(SpecificationError):
        f8.compile(manifest, [cast(TableSpecDict, raw_bad_anchor)])

    # Pass 1: descriptor column -> SpecificationError with table attribution
    raw_desc_table: TableSpecDict = {
        "id": "RawT",
        "title": "RawT",
        "columns": [{"kind": "data", "id": "d", "role": "descriptor", "headers": ["D"]}],
        "rows": [{"kind": "data", "id": "r1", "cells": {"d": "lbl"}}],
        "conditional_formats": [
            {
                "rows": ["r1"],
                "cols": ["d"],
                "rule": cf.cell_is("equal", "lbl", tone="positive"),
            }
        ],
    }
    with pytest.raises(SpecificationError) as spec_exc:
        f8.compile(manifest, [raw_desc_table])
    assert spec_exc.value.table == "RawT"

    # Post-Pass-4: static type mismatch -> F8Error (not SpecificationError)
    m_mismatch = Model("Mismatch")
    tm = m_mismatch.add_sheet("Main").add_table("TM", "TM")
    tm.add_column("c1", header="C1")
    tm.add_row("r1", cells={"c1": "not a number"})
    tm.add_conditional_format("r1", cf.cell_is("greater_than", 0.0, tone="positive"))
    with pytest.raises(F8Error) as eval_exc:
        m_mismatch.compile()
    assert type(eval_exc.value) is F8Error

    # Post-Pass-4: ValueLiteral::Null target on cell_compare -> F8Error
    m_null = Model("NullTarget")
    tn = m_null.add_sheet("Main").add_table("TN", "TN")
    tn.add_column("c1", header="C1")
    tn.add_row("r1", cells={"c1": None})
    tn.add_conditional_format("r1", cf.cell_is("equal", 0.0, tone="warning"))
    with pytest.raises(F8Error) as null_exc:
        m_null.compile()
    assert type(null_exc.value) is F8Error


def test_scenario_6_determinism_and_values_only_in_python() -> None:
    def build(with_cf: bool) -> Model:
        m = Model("Det")
        t = m.add_sheet("Main").add_table("T", "Performance")
        t.add_column("label", role="descriptor", header="Item")
        t.add_column("y1", header="2024E")
        t.add_column("y2", header="2025E")
        t.add_row(
            "rev", cells={"label": "Rev", "y1": 100.0, "y2": Cell(expr='@table["rev", "y1"] * 1.1')}
        )
        if with_cf:
            t.add_conditional_format(
                "rev", cf.cell_is("greater_than", 105.0, tone="positive", stop_if_true=True)
            )
            t.add_conditional_format("rev", cf.color_scale("sequential"))
        return m

    plain = build(False).compile()
    c1 = build(True).compile()
    c2 = build(True).compile()

    assert c1.summary() == plain.summary()
    assert c1.inspect_table("T") == plain.inspect_table("T")

    live1 = c1.emit_workbook()
    live2 = c2.emit_workbook()
    assert live1 == live2

    val1 = c1.emit_workbook({"values_only": True})
    val2 = c2.emit_workbook({"values_only": True})
    assert val1 == val2
    assert "<conditionalFormatting" in _read_xlsx_entry(val1, "xl/worksheets/sheet1.xml")
    assert _extract_dxfs(_read_xlsx_entry(val1, "xl/styles.xml")) == _extract_dxfs(
        _read_xlsx_entry(live1, "xl/styles.xml")
    )
