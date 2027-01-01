from __future__ import annotations

import gc
import math
from collections import OrderedDict
from collections.abc import Callable, Iterator, Mapping
from concurrent.futures import ThreadPoolExecutor
from types import MappingProxyType
from typing import cast, get_type_hints

import f8
import pytest
from f8 import (
    Cell,
    CellCoordinateKey,
    CellOverrides,
    CellScalarValue,
    CellValueLiteral,
    CompiledModel,
    F8Error,
    InspectionError,
    Model,
    ModelView,
    RecomputedModel,
    SpecificationError,
)
from f8.types import ModelView as TypesModelView


class CustomMapping(Mapping[CellCoordinateKey, float | int | str | bool | None]):
    """Minimal collections.abc.Mapping subclass to verify generic Mapping acceptance."""

    def __init__(self, data: dict[CellCoordinateKey, float | int | str | bool | None]) -> None:
        self._data = dict(data)

    def __getitem__(self, key: CellCoordinateKey) -> float | int | str | bool | None:
        return self._data[key]

    def __iter__(self) -> Iterator[CellCoordinateKey]:
        return iter(self._data)

    def __len__(self) -> int:
        return len(self._data)


def _build_multi_table_model(price: float = 50.0, tax_rate: float = 0.25) -> CompiledModel:
    m = Model("RecomputeParity")
    s1 = m.add_sheet("Inputs")
    drivers = s1.add_table("Drivers", "Key Drivers")
    drivers.add_column("item", role="descriptor", header="Item")
    drivers.add_column("val", header="Value")
    drivers.add_row("price", format="currency", decimals=1, cells={"item": "Price", "val": price})
    drivers.add_row("volume", format="number", decimals=0, cells={"item": "Volume", "val": 100.0})
    drivers.add_row(
        "tax_rate",
        format="percentage",
        decimals=1,
        cells={"item": "Tax Rate", "val": tax_rate},
    )

    s2 = m.add_sheet("Summary")
    inc = s2.add_table("Income", "Income Statement")
    inc.add_column("y1", header="Y1")
    inc.add_column("y2", header="Y2")
    inc.add_row(
        "revenue",
        format="currency",
        decimals=1,
        cells={
            "y1": Cell(expr='Drivers["price", "val"] * Drivers["volume", "val"]'),
            "y2": Cell(expr='Income["revenue", col.prev(1)] * 1.1'),
        },
    )
    inc.add_row(
        "tax",
        format="currency",
        decimals=1,
        expr='Income["revenue", @col] * Drivers["tax_rate", "val"]',
    )
    inc.add_row(
        "net_income",
        format="currency",
        decimals=1,
        expr='Income["revenue", @col] - Income["tax", @col]',
    )
    return m.compile()


def test_public_exports() -> None:
    assert "RecomputedModel" in f8.__all__
    assert "ModelView" in f8.__all__
    assert "CellCoordinateKey" in f8.__all__
    assert "CellOverrides" in f8.__all__
    assert f8.RecomputedModel is RecomputedModel
    assert f8.ModelView is ModelView
    assert ModelView is TypesModelView


def test_scenario_1_literal_override_and_compile_parity() -> None:
    compiled = _build_multi_table_model(price=50.0, tax_rate=0.25)
    fresh = _build_multi_table_model(price=75.0, tax_rate=0.20)

    overrides: CellOverrides = {
        'Drivers["price", "val"]': 75.0,
        ("Drivers", "tax_rate", "val"): 0.20,
    }
    recomputed = compiled.recompute(overrides)
    assert isinstance(recomputed, RecomputedModel)

    for coord in [
        ("Drivers", "price", "val"),
        ("Drivers", "volume", "val"),
        ("Drivers", "tax_rate", "val"),
        ("Income", "revenue", "y1"),
        ("Income", "revenue", "y2"),
        ("Income", "tax", "y1"),
        ("Income", "net_income", "y1"),
        ("Income", "net_income", "y2"),
    ]:
        t, r, c = coord
        assert recomputed.value(t, r, c) == fresh.value(t, r, c)
        assert recomputed.num(t, r, c) == fresh.num(t, r, c)
        assert recomputed.formatted(t, r, c) == fresh.formatted(t, r, c)

    # Original CompiledModel must remain immutable
    assert compiled.num("Drivers", "price", "val") == 50.0
    assert compiled.num("Income", "revenue", "y1") == 5000.0
    assert compiled.num("Income", "net_income", "y1") == 3750.0


def test_scenario_2_formula_cell_pinning() -> None:
    m = Model("Chain")
    t = m.add_sheet("S1").add_table("T", "Chain")
    t.add_column("c1", header="C1")
    t.add_row("a", cells={"c1": 10.0})
    t.add_row("b", expr='T["a", @col] * 2')
    t.add_row("c", expr='T["b", @col] + 5')
    compiled = m.compile()

    recomputed = compiled.recompute({'T["b", "c1"]': 100})
    assert recomputed.num("T", "a", "c1") == 10.0
    assert recomputed.num("T", "b", "c1") == 100.0
    assert recomputed.num("T", "c", "c1") == 105.0
    assert compiled.num("T", "b", "c1") == 20.0
    assert compiled.num("T", "c", "c1") == 25.0


def test_scenario_3_chained_recompute_pin_isolation_and_mappings() -> None:
    m = Model("Diamond")
    t = m.add_sheet("S1").add_table("D", "Diamond")
    t.add_column("c1", header="C1")
    t.add_row("a", cells={"c1": 10.0})
    t.add_row("b", expr='D["a", @col] * 2')
    t.add_row("d", expr='D["a", @col] * 3')
    t.add_row("c", expr='D["b", @col] + D["d", @col]')
    compiled = m.compile()

    r1 = compiled.recompute(OrderedDict([(('D["b", "c1"]'), 50.0)]))
    r2 = r1.recompute(MappingProxyType({("D", "a", "c1"): 100.0}))
    r3 = r1.recompute(CustomMapping({'D["b", "c1"]': 60.0}))

    # r2 keeps b pinned at 50 while updating d=300 and c=350
    assert r2.num("D", "a", "c1") == 100.0
    assert r2.num("D", "b", "c1") == 50.0
    assert r2.num("D", "d", "c1") == 300.0
    assert r2.num("D", "c", "c1") == 350.0

    # r3 updates b=60 and c=90 while keeping a=10 and d=30
    assert r3.num("D", "a", "c1") == 10.0
    assert r3.num("D", "b", "c1") == 60.0
    assert r3.num("D", "d", "c1") == 30.0
    assert r3.num("D", "c", "c1") == 90.0

    # r1 remains immutable
    assert r1.num("D", "a", "c1") == 10.0
    assert r1.num("D", "b", "c1") == 50.0
    assert r1.num("D", "c", "c1") == 80.0


def test_scenario_4_noop_pin_neg_zero_and_empty_overrides() -> None:
    m = Model("NegZero")
    t = m.add_sheet("S1").add_table("Z", "Zero")
    t.add_column("c1", header="C1")
    t.add_row("a", cells={"c1": 0.0})
    t.add_row("b", expr='Z["a", @col] * 2')
    t.add_row("c", expr='Z["b", @col] + 5')
    compiled = m.compile()

    r1 = compiled.recompute({'Z["b", "c1"]': -0.0})
    b_val = r1.num("Z", "b", "c1")
    assert b_val == 0.0
    assert math.copysign(1.0, b_val) == 1.0

    r2 = r1.recompute({'Z["a", "c1"]': 10.0})
    b_val2 = r2.num("Z", "b", "c1")
    assert b_val2 == 0.0
    assert math.copysign(1.0, b_val2) == 1.0
    assert r2.num("Z", "c", "c1") == 5.0

    r0 = compiled.recompute({})
    assert r0.num("Z", "a", "c1") == compiled.num("Z", "a", "c1")
    assert r0.num("Z", "b", "c1") == compiled.num("Z", "b", "c1")
    assert r0.num("Z", "c", "c1") == compiled.num("Z", "c", "c1")


def test_scenario_5_runtime_domain_errors_and_canonical_errors() -> None:
    m = Model("Errors")
    s1 = m.add_sheet("SheetA")
    ta = s1.add_table("TA", "Table A")
    ta.add_column("c1", header="C1")
    ta.add_column("c2", header="C2")
    ta.add_row("num", cells={"c1": 10.0, "c2": 20.0})
    ta.add_row("denom", cells={"c1": 2.0, "c2": 0.0})
    ta.add_row("ratio", expr='TA["num", @col] / TA["denom", @col]')

    s2 = m.add_sheet("SheetB")
    tb = s2.add_table("TB", "Table B")
    tb.add_column("c1", header="C1")
    tb.add_row("x", cells={"c1": 4.0})
    tb.add_row("log_x", expr='LN(TB["x", @col])')

    compiled = m.compile()
    assert len(compiled.errors()) == 1

    r_err = compiled.recompute({'TA["denom", "c1"]': 0.0, 'TB["x", "c1"]': -1.0})
    assert r_err.value("TA", "ratio", "c1") == "#DIV/0!"
    assert r_err.formatted("TA", "ratio", "c1") == "#DIV/0!"
    with pytest.raises(TypeError):
        r_err.num("TA", "ratio", "c1")

    errs = r_err.errors()
    coords = [
        (e["coordinate"]["table"], e["coordinate"]["row"], e["coordinate"]["col"]) for e in errs
    ]
    assert coords == [
        ("TA", "ratio", "c1"),
        ("TA", "ratio", "c2"),
        ("TB", "log_x", "c1"),
    ]
    assert [e["error"] for e in errs] == ["#DIV/0!", "#DIV/0!", "#NUM!"]

    r_clear = compiled.recompute({'TA["denom", "c2"]': 4.0})
    assert r_clear.errors() == []
    assert r_clear.num("TA", "ratio", "c2") == 5.0


def test_scenario_6_type_changing_and_null_overrides() -> None:
    m = Model("Types")
    t = m.add_sheet("S1").add_table("T", "Types")
    t.add_column("c1", header="C1")
    t.add_row("x", cells={"c1": 10.0})
    t.add_row("y", cells={"c1": 20.0})
    t.add_row("null_cell", cells={"c1": None})
    t.add_row("flag", cells={"c1": False})
    t.add_row("arith", expr='T["x", @col] + 1')
    t.add_row("dormant", expr='IF(TRUE, 1, T["x", @col])')
    t.add_row("opt", expr='SUM(T["x".."y", @col])')
    t.add_row("lazy", expr='IF(T["flag", @col], T["null_cell", @col], 5)')
    compiled = m.compile()

    # Type violation into arithmetic & dormant IF -> exact base F8Error (never #VALUE!)
    with pytest.raises(
        F8Error, match=r"invalid operand type for '\+': expected number, found text"
    ) as exc_type:
        compiled.recompute({'T["x", "c1"]': "bad"})
    assert type(exc_type.value) is F8Error

    # Null into arithmetic -> exact base F8Error
    with pytest.raises(F8Error, match=r"operand for '\+' evaluated to an empty cell") as exc_null:
        compiled.recompute({'T["x", "c1"]': None})
    assert type(exc_null.value) is F8Error

    # Flipping lazy branch onto dormant Null -> exact base F8Error
    with pytest.raises(
        F8Error,
        match=(
            r"argument for parameter 'value_if_true' at position 2 of 'IF'"
            r" evaluated to an empty cell"
        ),
    ) as exc_lazy:
        compiled.recompute({'T["flag", "c1"]': True})
    assert type(exc_lazy.value) is F8Error

    # AllowInSlice SUM: Null <-> finite number succeeds with compile parity
    m2 = Model("SliceNull")
    t2 = m2.add_sheet("S1").add_table("T", "Slice")
    t2.add_column("c1", header="C1")
    t2.add_row("x", cells={"c1": None})
    t2.add_row("y", cells={"c1": 20.0})
    t2.add_row("opt", expr='SUM(T["x".."y", @col])')
    compiled2 = m2.compile()
    assert compiled2.num("T", "opt", "c1") == 20.0

    r_num = compiled2.recompute({'T["x", "c1"]': 15.0})
    assert r_num.num("T", "opt", "c1") == 35.0
    r_back_null = r_num.recompute({'T["y", "c1"]': None})
    assert r_back_null.num("T", "opt", "c1") == 15.0
    assert r_back_null.value("T", "y", "c1") is None


def test_scenario_7_strict_input_validation_and_bool_semantics() -> None:
    m = Model("Validation")
    t = m.add_sheet("S1").add_table("T", "T")
    t.add_column("c1", header="C1")
    t.add_row("num_in", cells={"c1": 10.0})
    t.add_row("arith", expr='T["num_in", @col] + 1')
    t.add_row("flag", cells={"c1": False})
    t.add_row("picked", expr='IF(T["flag", @col], 100, 200)')
    compiled = m.compile()

    recompute_dyn: Callable[[object], RecomputedModel] = cast(
        Callable[[object], RecomputedModel],
        compiled.recompute,
    )

    # Malformed coordinates -> InspectionError
    with pytest.raises(InspectionError):
        compiled.recompute({"not_a_coord": 1.0})
    with pytest.raises(InspectionError):
        compiled.recompute({("", "num_in", "c1"): 1.0})
    with pytest.raises(InspectionError):
        compiled.recompute({("123", "num_in", "c1"): 1.0})

    # Unknown existing-syntax coordinates -> InspectionError
    with pytest.raises(InspectionError):
        compiled.recompute({'T["missing", "c1"]': 1.0})
    with pytest.raises(InspectionError):
        compiled.recompute({("T", "missing", "c1"): 1.0})

    # Duplicate resolved CellIds -> SpecificationError
    with pytest.raises(SpecificationError):
        compiled.recompute({'T["num_in", "c1"]': 1.0, "T[num_in, c1]": 2.0})
    with pytest.raises(SpecificationError):
        compiled.recompute({'T["num_in", "c1"]': 1.0, ("T", "num_in", "c1"): 2.0})

    # Non-finite floats & overflowing Python ints -> SpecificationError (including on missing cell)
    for bad_num in [float("nan"), float("inf"), float("-inf")]:
        with pytest.raises(SpecificationError):
            compiled.recompute({'T["num_in", "c1"]': bad_num})
    for overflow_num in [10**400, -(10**400)]:
        with pytest.raises(SpecificationError) as overflow_exc:
            compiled.recompute({'T["num_in", "c1"]': overflow_num})
        assert overflow_exc.value.table == "T"
        assert isinstance(overflow_exc.value.__cause__, OverflowError)
    with pytest.raises(SpecificationError) as nan_missing_exc:
        compiled.recompute({'T["missing", "c1"]': float("nan")})
    assert nan_missing_exc.value.table == "T"

    # Non-mapping containers (including list/tuple where PyMapping_Check is true)
    for bad_container in [[], [("T[num_in, c1]", 1.0)], (), "T[num_in, c1]", 42, None, {"a"}]:
        with pytest.raises(SpecificationError):
            recompute_dyn(bad_container)

    # Wrong-shape tuple keys & invalid key types -> SpecificationError
    for bad_key in [("T", "num_in"), ("T", "num_in", "c1", "extra"), ("T", "num_in", 1), 123, None]:
        with pytest.raises(SpecificationError):
            recompute_dyn({bad_key: 1.0})

    # Invalid value types -> SpecificationError
    for bad_val in [[1.0], {"a": 1}, object(), 1 + 2j]:
        with pytest.raises(SpecificationError):
            recompute_dyn({'T["num_in", "c1"]': bad_val})

    # Python bool strictly maps to Boolean, NOT Number!
    with pytest.raises(
        F8Error, match=r"invalid operand type for '\+': expected number, found boolean"
    ) as exc_true:
        compiled.recompute({'T["num_in", "c1"]': True})
    assert type(exc_true.value) is F8Error
    with pytest.raises(
        F8Error, match=r"invalid operand type for '\+': expected number, found boolean"
    ) as exc_false:
        compiled.recompute({'T["num_in", "c1"]': False})
    assert type(exc_false.value) is F8Error

    r_flag = compiled.recompute({("T", "flag", "c1"): True})
    flag_val = r_flag.value("T", "flag", "c1")
    assert flag_val is True
    assert type(flag_val) is bool
    assert r_flag.num("T", "picked", "c1") == 100.0
    with pytest.raises(TypeError):
        r_flag.num("T", "flag", "c1")

    # 3-tuple key resolves identically to string key
    r_str = compiled.recompute({'T["num_in", "c1"]': 25.0})
    r_tup = compiled.recompute({("T", "num_in", "c1"): 25.0})
    assert r_str.num('T["arith", "c1"]') == r_tup.num("T", "arith", "c1") == 26.0


def test_scenario_8_formatting_unit_and_parent_gc_independence() -> None:
    def make_recomputed() -> RecomputedModel:
        compiled = _build_multi_table_model(price=50.0, tax_rate=0.25)
        return compiled.recompute({'Drivers["price", "val"]': -1.5})

    recomputed = make_recomputed()
    gc.collect()

    assert recomputed.formatted("Income", "revenue", "y1") == "($150.0)"
    assert recomputed.formatted("Income", "revenue", "y1", unit="M") == "($150.0M)"
    assert recomputed.formatted('Income["revenue", "y1"]', unit="M") == "($150.0M)"
    assert recomputed.formatted("Drivers", "tax_rate", "val") == "25.0%"


def test_typed_and_inferred_override_mappings() -> None:
    compiled = _build_multi_table_model(price=50.0, tax_rate=0.25)

    typed_str_overrides: dict[str, float] = {'Drivers["price", "val"]': 60.0}
    inferred_str_overrides = {'Drivers["price", "val"]': 65.0}

    typed_tuple_overrides: dict[tuple[str, str, str], float] = {
        ("Drivers", "tax_rate", "val"): 0.20
    }
    inferred_tuple_overrides = {("Drivers", "tax_rate", "val"): 0.30}

    typed_mixed_overrides: dict[CellCoordinateKey, CellValueLiteral] = {
        'Drivers["price", "val"]': 70.0,
        ("Drivers", "tax_rate", "val"): 0.10,
    }
    inferred_mixed_overrides = {
        'Drivers["price", "val"]': 80.0,
        ("Drivers", "price", "item"): "Revised Price",
    }

    r_typed_str = compiled.recompute(typed_str_overrides)
    r_inferred_str = compiled.recompute(inferred_str_overrides)
    r_typed_tuple = compiled.recompute(typed_tuple_overrides)
    r_inferred_tuple = compiled.recompute(inferred_tuple_overrides)
    r_typed_mixed = compiled.recompute(typed_mixed_overrides)
    r_inferred_mixed = compiled.recompute(inferred_mixed_overrides)

    assert r_typed_str.num("Income", "revenue", "y1") == 6000.0
    assert r_inferred_str.num("Income", "revenue", "y1") == 6500.0
    assert r_typed_tuple.num("Income", "net_income", "y1") == 4000.0
    assert r_inferred_tuple.num("Income", "net_income", "y1") == 3500.0
    assert r_typed_mixed.num("Income", "net_income", "y1") == 6300.0
    assert r_inferred_mixed.num("Income", "revenue", "y1") == 8000.0
    assert r_inferred_mixed.value("Drivers", "price", "item") == "Revised Price"

    chained_typed_str = r_typed_tuple.recompute(typed_str_overrides)
    chained_inferred_str = r_typed_tuple.recompute(inferred_str_overrides)
    chained_typed_tuple = r_typed_str.recompute(typed_tuple_overrides)
    chained_inferred_tuple = r_typed_str.recompute(inferred_tuple_overrides)
    chained_typed_mixed = r_typed_str.recompute(typed_mixed_overrides)
    chained_inferred_mixed = r_typed_tuple.recompute(inferred_mixed_overrides)

    assert chained_typed_str.num("Income", "net_income", "y1") == 4800.0
    assert chained_inferred_str.num("Income", "net_income", "y1") == 5200.0
    assert chained_typed_tuple.num("Income", "net_income", "y1") == 4800.0
    assert chained_inferred_tuple.num("Income", "net_income", "y1") == 4200.0
    assert chained_typed_mixed.num("Income", "net_income", "y1") == 6300.0
    assert chained_inferred_mixed.num("Income", "net_income", "y1") == 6400.0
    assert chained_inferred_mixed.value("Drivers", "price", "item") == "Revised Price"


def test_recomputed_model_errors_atomicity_accessors_and_gc_chaining() -> None:
    m = Model("RecomputedEdges")
    t = m.add_sheet("S1").add_table("T", "Edges")
    t.add_column("c1", header="C1")
    t.add_row("a", cells={"c1": 10.0})
    t.add_row("b", expr='T["a", @col] * 2')
    t.add_row("denom", cells={"c1": 0.0})
    t.add_row("ratio", expr='T["a", @col] / T["denom", @col]')
    t.add_row("label", cells={"c1": "ok"})
    t.add_row("flag", cells={"c1": False})
    t.add_row("blank", cells={"c1": None})
    compiled = m.compile()

    r1 = compiled.recompute({'T["b", "c1"]': 50.0})
    recompute_dyn: Callable[[object], RecomputedModel] = cast(
        Callable[[object], RecomputedModel],
        r1.recompute,
    )

    # Chained RecomputedModel.recompute enforces all validation errors and preserves r1 intact
    with pytest.raises(InspectionError):
        r1.recompute({"not_a_coord": 1.0})
    with pytest.raises(InspectionError):
        r1.recompute({'T["missing", "c1"]': 1.0})
    with pytest.raises(SpecificationError):
        r1.recompute({'T["a", "c1"]': float("nan")})
    with pytest.raises(SpecificationError):
        recompute_dyn([("T[a, c1]", 1.0)])
    with pytest.raises(SpecificationError):
        r1.recompute(CustomMapping({'T["a", "c1"]': 1.0, ("T", "a", "c1"): 2.0}))
    with pytest.raises(
        F8Error, match=r"invalid operand type for '/': expected number, found text"
    ) as exc_chained_type:
        r1.recompute({'T["a", "c1"]': "bad"})
    assert type(exc_chained_type.value) is F8Error

    # r1 remains completely valid and unchanged after failed chained calls
    assert r1.num("T", "b", "c1") == 50.0
    assert r1.value('T["a", "c1"]') == 10.0
    assert r1.value('T["label", "c1"]') == "ok"
    assert r1.value('T["flag", "c1"]') is False
    assert r1.value('T["blank", "c1"]') is None

    # Accessor error paths on RecomputedModel
    with pytest.raises(InspectionError):
        r1.value("T", "missing", "c1")
    with pytest.raises(InspectionError):
        r1.value("bad_coord")
    with pytest.raises(InspectionError):
        r1.num("T", "missing", "c1")
    with pytest.raises(InspectionError):
        r1.formatted("T", "missing", "c1")
    with pytest.raises(TypeError):
        r1.num("T", "label", "c1")
    with pytest.raises(TypeError):
        r1.num("T", "blank", "c1")

    # Verify full CellError payload fields on RecomputedModel.errors() & direct error-cell pinning
    base_errs = compiled.errors()
    errs = r1.errors()
    assert len(errs) == 1
    err = errs[0]
    assert err["sheet"] == "S1"
    assert err["error"] == "#DIV/0!"
    assert err["physical_address"].startswith("'S1'!")
    assert err["physical_address"] == base_errs[0]["physical_address"]
    assert err["formula_expr"] == 'T["a", @col] / T["denom", @col]'
    assert err["excel_formula"] is not None
    assert err["excel_formula"].startswith("=")
    assert err["excel_formula"] == base_errs[0]["excel_formula"]

    r_pinned_err = r1.recompute({'T["ratio", "c1"]': 42.0})
    assert r_pinned_err.errors() == []
    assert r_pinned_err.num("T", "ratio", "c1") == 42.0

    # Non-zero -> -0.0 normalizes to positive 0.0
    r_neg0 = r1.recompute({'T["a", "c1"]': -0.0})
    a_val = r_neg0.num("T", "a", "c1")
    assert a_val == 0.0
    assert math.copysign(1.0, a_val) == 1.0

    # Chained empty override preserves prior pins
    r_empty = r1.recompute({})
    r_after_empty = r_empty.recompute({'T["a", "c1"]': 99.0})
    assert r_after_empty.num("T", "b", "c1") == 50.0

    # Parent GC independence extends to chained recompute() and errors()
    def make_detached() -> RecomputedModel:
        local = _build_multi_table_model(price=50.0, tax_rate=0.25)
        return local.recompute({'Drivers["price", "val"]': 60.0})

    detached = make_detached()
    gc.collect()
    chained = detached.recompute({'Drivers["tax_rate", "val"]': 0.10})
    assert chained.num("Income", "net_income", "y1") == 5400.0
    assert chained.errors() == []


def test_special_character_coordinates_and_0d_formatting() -> None:
    m = Model("SpecialCoords")
    t = m.add_sheet("S1").add_table("T", "Special")
    t.add_column("col 1", header="Col 1")
    t.add_row(
        'row", "y',
        cells={
            "col 1": Cell(value=100.0, format="currency", decimals=2, currency="eur"),
        },
    )
    t.add_row("doubled", expr=r'T["row\", \"y", "col 1"] * 2')
    compiled = m.compile()

    ir_key = r'T["row\", \"y", "col 1"]'
    tup_key = ('row", "y', "col 1")

    r_str = compiled.recompute({ir_key: -1234.5})
    r_tup = compiled.recompute({("T", tup_key[0], tup_key[1]): -1234.5})
    assert r_str.formatted("T", 'row", "y', "col 1") == "(€1,234.50)"
    assert r_tup.formatted(ir_key) == "(€1,234.50)"
    assert r_str.num("T", "doubled", "col 1") == r_tup.num("T", "doubled", "col 1") == -2469.0

    # Duplicate detection works across escaped canonical string and 3-tuple key
    with pytest.raises(SpecificationError):
        compiled.recompute({ir_key: 1.0, ("T", 'row", "y', "col 1"): 2.0})


def test_lookup_iferror_and_persisted_error_type_parity() -> None:
    m = Model("LookupAndErrorTypes")
    s = m.add_sheet("S1")

    cat = s.add_table("Cat", "Catalog")
    cat.add_column("code", role="descriptor", header="Code")
    cat.add_column("price", header="Price")
    cat.add_row("r1", cells={"code": "A", "price": 10.0})
    cat.add_row("r2", cells={"code": "B", "price": 20.0})
    cat.add_row("r3", cells={"code": "C", "price": None})

    q = s.add_table("Q", "Query")
    q.add_column("v", header="Val")
    q.add_row("key", cells={"v": "A"})
    q.add_row(
        "found",
        expr='XLOOKUP(Q["key", @col], Cat["r1".."r3", "code"], Cat["r1".."r3", "price"], 0)',
    )
    q.add_row("d", cells={"v": 0.0})
    q.add_row("ratio", expr='10 / Q["d", @col]')
    q.add_row("safe", expr='IFERROR(Q["ratio", @col], 99)')
    q.add_row("x", cells={"v": None})
    q.add_row("pick", expr='IF(TRUE, Q["ratio", @col], Q["x", @col])')

    compiled = m.compile()
    assert compiled.num("Q", "safe", "v") == 99.0

    # Descriptor override feeds XLOOKUP
    r_desc = compiled.recompute({("Cat", "r2", "code"): "Z", ("Q", "key", "v"): "Z"})
    assert r_desc.num("Q", "found", "v") == 20.0

    # Selecting Null row via XLOOKUP fails Stage B with exact base F8Error
    with pytest.raises(
        F8Error,
        match=(
            r"argument for parameter 'return_array' at position 3 of 'XLOOKUP'"
            r" evaluated to an empty cell"
        ),
    ) as exc_lookup_null:
        compiled.recompute({("Q", "key", "v"): "C"})
    assert type(exc_lookup_null.value) is F8Error

    # Persisted static Some(Number) on base Error(Div0) ratio rejects x="hello" in Stage A
    with pytest.raises(
        F8Error, match=r"incompatible branch return types in 'IF'.*expected number, found text"
    ) as exc_persisted_type:
        compiled.recompute({("Q", "x", "v"): "hello"})
    assert type(exc_persisted_type.value) is F8Error


def test_concurrent_recompute_thread_pool() -> None:
    compiled = _build_multi_table_model(price=50.0, tax_rate=0.25)

    def run_case(i: int) -> tuple[float, float]:
        price = float(i * 10)
        rec = compiled.recompute({'Drivers["price", "val"]': price})
        return rec.num("Income", "revenue", "y1"), rec.num("Income", "net_income", "y1")

    with ThreadPoolExecutor(max_workers=4) as pool:
        results = list(pool.map(run_case, range(1, 21)))

    for i, (rev, net) in enumerate(results, start=1):
        expected_rev = float(i * 10) * 100.0
        assert rev == expected_rev
        assert net == expected_rev * 0.75


def test_model_view_protocol_accepts_compiled_and_recomputed() -> None:
    def extract_snapshot(
        view: ModelView,
        shock_price: float,
    ) -> tuple[CellScalarValue, float, str, int, float]:
        val = view.value('Income["revenue", "y1"]')
        net = view.num("Income", "net_income", "y1")
        fmt = view.formatted("Income", "revenue", "y1", unit="M")
        err_count = len(view.errors())
        shocked = view.recompute({("Drivers", "price", "val"): shock_price})
        return val, net, fmt, err_count, shocked.num("Income", "net_income", "y1")

    compiled = _build_multi_table_model(price=50.0, tax_rate=0.25)
    recomputed = compiled.recompute({'Drivers["tax_rate", "val"]': 0.20})

    assert isinstance(compiled, ModelView)
    assert isinstance(recomputed, ModelView)
    assert not isinstance(object(), ModelView)
    assert get_type_hints(ModelView.recompute)["return"] is RecomputedModel

    assert extract_snapshot(compiled, 60.0) == (5000.0, 3750.0, "$5,000.0M", 0, 4500.0)
    assert extract_snapshot(recomputed, 60.0) == (5000.0, 4000.0, "$5,000.0M", 0, 4800.0)
