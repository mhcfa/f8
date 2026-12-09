from __future__ import annotations

import gc
import math
from collections import OrderedDict
from collections.abc import Callable, Iterator, Mapping
from types import MappingProxyType
from typing import cast

import f8
import pytest
from f8 import (
    Cell,
    CellCoordinateKey,
    CellOverrides,
    CellValueLiteral,
    CompiledModel,
    F8Error,
    InspectionError,
    Model,
    RecomputedModel,
    SpecificationError,
)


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
    assert "CellCoordinateKey" in f8.__all__
    assert "CellOverrides" in f8.__all__
    assert f8.RecomputedModel is RecomputedModel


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

    # Type violation into arithmetic & dormant IF -> F8Error (never #VALUE!)
    with pytest.raises(F8Error):
        compiled.recompute({'T["x", "c1"]': "bad"})

    # Null into arithmetic -> F8Error
    with pytest.raises(F8Error):
        compiled.recompute({'T["x", "c1"]': None})

    # Flipping lazy branch onto dormant Null -> F8Error
    with pytest.raises(F8Error):
        compiled.recompute({'T["flag", "c1"]': True})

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
    with pytest.raises(F8Error):
        compiled.recompute({'T["num_in", "c1"]': True})
    with pytest.raises(F8Error):
        compiled.recompute({'T["num_in", "c1"]': False})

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
