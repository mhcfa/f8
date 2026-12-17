"""Helpers and eager validators for value-based conditional formatting rules."""

from __future__ import annotations

import math
from collections.abc import Mapping
from typing import Literal, cast, overload

from f8.types import (
    CellCompareRuleDict,
    CellComparisonOp,
    ColorScalePalette,
    ConditionalFormatRuleDict,
    DiscreteFormatStyleDict,
    HighestScaleAnchorDict,
    LowestScaleAnchorDict,
    NumberScaleAnchorDict,
    NumberThresholdDict,
    PercentileScaleAnchorDict,
    ScaleAnchorDict,
    ScaleDirection,
    SemanticTone,
    TextThresholdDict,
    ThreeColorScaleRuleDict,
    ThresholdValueDict,
    ToneStyleMode,
    TwoColorScaleRuleDict,
)

MAX_EXCEL_FORMULA_STRING_UTF16 = 255

_VALID_TONES: frozenset[str] = frozenset({"positive", "negative", "warning", "neutral"})
_VALID_MODES: frozenset[str] = frozenset({"fill_and_text", "fill_only", "text_only"})
_VALID_OPS: frozenset[str] = frozenset(
    {
        "equal",
        "not_equal",
        "greater_than",
        "greater_than_or_equal",
        "less_than",
        "less_than_or_equal",
    }
)
_ORDERING_OPS: frozenset[str] = frozenset(
    {"greater_than", "greater_than_or_equal", "less_than", "less_than_or_equal"}
)
_VALID_DIRECTIONS: frozenset[str] = frozenset({"high_is_good", "low_is_good"})
_VALID_PALETTES: frozenset[str] = frozenset({"diverging", "sequential"})

_ALLOWED_CELL_COMPARE_KEYS: frozenset[str] = frozenset(
    {"kind", "op", "value", "style", "stop_if_true"}
)
_ALLOWED_TWO_COLOR_KEYS: frozenset[str] = frozenset({"kind", "direction", "min", "max"})
_ALLOWED_THREE_COLOR_KEYS: frozenset[str] = frozenset({"kind", "direction", "min", "mid", "max"})
_ALLOWED_STYLE_KEYS: frozenset[str] = frozenset({"tone", "mode"})
_ALLOWED_THRESHOLD_KEYS: frozenset[str] = frozenset({"kind", "value"})
_ALLOWED_UNIT_ANCHOR_KEYS: frozenset[str] = frozenset({"kind"})
_ALLOWED_VALUE_ANCHOR_KEYS: frozenset[str] = frozenset({"kind", "value"})

type _AnchorSlot = Literal["min", "mid", "max"]


def _utf16_len(s: str) -> int:
    return len(s.encode("utf-16-le")) // 2


def _coerce_finite_float(value: object, label: str) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        msg = (
            f"{label} must be a finite int or float (bool is not allowed), "
            f"got {type(value).__name__}"
        )
        raise TypeError(msg)
    try:
        as_float = float(value)
    except OverflowError as err:
        msg = f"{label} is out of float range: {value!r}"
        raise ValueError(msg) from err
    if not math.isfinite(as_float):
        msg = f"{label} must be finite, got {value!r}"
        raise ValueError(msg)
    return as_float


def _validate_bool(value: object, field_name: str) -> bool:
    if not isinstance(value, bool):
        msg = f"'{field_name}' must be a bool, got {type(value).__name__}"
        raise TypeError(msg)
    return value


def _validate_op(op: object) -> CellComparisonOp:
    if not isinstance(op, str):
        msg = f"Comparison operator 'op' must be a str, got {type(op).__name__}"
        raise TypeError(msg)
    if op not in _VALID_OPS:
        msg = f"Invalid comparison operator {op!r}; expected one of {sorted(_VALID_OPS)}"
        raise ValueError(msg)
    return cast(CellComparisonOp, op)


def _validate_tone(tone: object) -> SemanticTone:
    if not isinstance(tone, str):
        msg = f"Conditional format 'tone' must be a str, got {type(tone).__name__}"
        raise TypeError(msg)
    if tone not in _VALID_TONES:
        msg = f"Invalid semantic tone {tone!r}; expected one of {sorted(_VALID_TONES)}"
        raise ValueError(msg)
    return cast(SemanticTone, tone)


def _validate_mode(mode: object) -> ToneStyleMode:
    if not isinstance(mode, str):
        msg = f"Conditional format 'mode' must be a str, got {type(mode).__name__}"
        raise TypeError(msg)
    if mode not in _VALID_MODES:
        msg = f"Invalid tone style mode {mode!r}; expected one of {sorted(_VALID_MODES)}"
        raise ValueError(msg)
    return cast(ToneStyleMode, mode)


def _validate_direction(direction: object) -> ScaleDirection:
    if not isinstance(direction, str):
        msg = f"Color scale 'direction' must be a str, got {type(direction).__name__}"
        raise TypeError(msg)
    if direction not in _VALID_DIRECTIONS:
        msg = f"Invalid scale direction {direction!r}; expected 'high_is_good' or 'low_is_good'"
        raise ValueError(msg)
    return cast(ScaleDirection, direction)


def _validate_palette(palette: object) -> ColorScalePalette:
    if not isinstance(palette, str):
        msg = f"Color scale 'palette' must be a str, got {type(palette).__name__}"
        raise TypeError(msg)
    if palette not in _VALID_PALETTES:
        msg = f"Invalid color scale palette {palette!r}; expected 'diverging' or 'sequential'"
        raise ValueError(msg)
    return cast(ColorScalePalette, palette)


def _validate_text_threshold_str(text: str, op: CellComparisonOp) -> TextThresholdDict:
    if op in _ORDERING_OPS:
        msg = f"Text threshold cannot use ordering operator {op!r}; use 'equal' or 'not_equal'"
        raise ValueError(msg)
    utf16_len = _utf16_len(text)
    if utf16_len > MAX_EXCEL_FORMULA_STRING_UTF16:
        msg = (
            f"Text threshold length ({utf16_len} UTF-16 code units) exceeds Excel's "
            f"maximum ({MAX_EXCEL_FORMULA_STRING_UTF16})"
        )
        raise ValueError(msg)
    return {"kind": "text", "value": text}


def _coerce_raw_threshold(value: object, op: CellComparisonOp) -> ThresholdValueDict:
    if isinstance(value, bool):
        msg = "Conditional format threshold cannot be a bool; use a finite number or text string"
        raise TypeError(msg)
    if isinstance(value, (int, float)):
        num_threshold: NumberThresholdDict = {
            "kind": "number",
            "value": _coerce_finite_float(value, "Conditional format threshold"),
        }
        return num_threshold
    if isinstance(value, str):
        return _validate_text_threshold_str(value, op)
    msg = (
        "Conditional format threshold must be a finite int, float, or str, "
        f"got {type(value).__name__}"
    )
    raise TypeError(msg)


def _reject_unknown_keys(
    mapping: Mapping[object, object], allowed: frozenset[str], label: str
) -> None:
    unknown = sorted(str(k) for k in mapping if not isinstance(k, str) or k not in allowed)
    if unknown:
        msg = f"Unknown {label} key(s): {', '.join(unknown)}"
        raise ValueError(msg)


def _validate_anchor_for_slot(anchor: object, slot: _AnchorSlot) -> ScaleAnchorDict:
    if not isinstance(anchor, Mapping):
        msg = (
            f"Color scale '{slot}' anchor must be a ScaleAnchor dict (e.g. cf.lowest(), "
            f"cf.number(v), cf.percentile(v)), got {type(anchor).__name__}"
        )
        raise TypeError(msg)

    mapping = cast(Mapping[object, object], anchor)
    kind = mapping.get("kind")
    if not isinstance(kind, str):
        msg = f"Color scale '{slot}' anchor requires a string 'kind'"
        raise ValueError(msg)

    if kind == "lowest":
        _reject_unknown_keys(mapping, _ALLOWED_UNIT_ANCHOR_KEYS, f"scale anchor '{slot}'")
        if slot != "min":
            msg = f"Scale anchor 'lowest' is only valid on 'min', not '{slot}'"
            raise ValueError(msg)
        return {"kind": "lowest"}

    if kind == "highest":
        _reject_unknown_keys(mapping, _ALLOWED_UNIT_ANCHOR_KEYS, f"scale anchor '{slot}'")
        if slot != "max":
            msg = f"Scale anchor 'highest' is only valid on 'max', not '{slot}'"
            raise ValueError(msg)
        return {"kind": "highest"}

    if kind == "number":
        _reject_unknown_keys(mapping, _ALLOWED_VALUE_ANCHOR_KEYS, f"scale anchor '{slot}'")
        if "value" not in mapping:
            msg = f"Number scale anchor '{slot}' requires 'value'"
            raise ValueError(msg)
        val = _coerce_finite_float(mapping["value"], f"Scale anchor '{slot}' value")
        return {"kind": "number", "value": val}

    if kind == "percentile":
        _reject_unknown_keys(mapping, _ALLOWED_VALUE_ANCHOR_KEYS, f"scale anchor '{slot}'")
        if "value" not in mapping:
            msg = f"Percentile scale anchor '{slot}' requires 'value'"
            raise ValueError(msg)
        val = _coerce_finite_float(mapping["value"], f"Scale anchor '{slot}' percentile")
        if val < 0.0 or val > 100.0:
            msg = f"Scale anchor '{slot}' percentile must be in [0.0, 100.0], got {val!r}"
            raise ValueError(msg)
        return {"kind": "percentile", "value": val}

    msg = (
        f"Invalid scale anchor kind {kind!r} on '{slot}'; "
        "expected 'lowest', 'highest', 'number', or 'percentile'"
    )
    raise ValueError(msg)


def _validate_anchor_pair(
    lower_slot: _AnchorSlot,
    lower: ScaleAnchorDict,
    upper_slot: _AnchorSlot,
    upper: ScaleAnchorDict,
) -> None:
    if lower["kind"] == "number" and upper["kind"] == "number" and lower["value"] > upper["value"]:
        msg = (
            f"Inverted color scale bounds: '{lower_slot}' ({lower['value']}) "
            f"exceeds '{upper_slot}' ({upper['value']})"
        )
        raise ValueError(msg)
    if (
        lower["kind"] == "percentile"
        and upper["kind"] == "percentile"
        and lower["value"] > upper["value"]
    ):
        msg = (
            f"Inverted color scale bounds: '{lower_slot}' ({lower['value']}) "
            f"exceeds '{upper_slot}' ({upper['value']})"
        )
        raise ValueError(msg)


def lowest() -> LowestScaleAnchorDict:
    """Returns a `lowest` color-scale anchor (valid for `min`)."""
    return {"kind": "lowest"}


def highest() -> HighestScaleAnchorDict:
    """Returns a `highest` color-scale anchor (valid for `max`)."""
    return {"kind": "highest"}


def number(value: int | float) -> NumberScaleAnchorDict:
    """Returns a fixed numeric color-scale anchor."""
    return {"kind": "number", "value": _coerce_finite_float(value, "Scale anchor number")}


def percentile(value: int | float) -> PercentileScaleAnchorDict:
    """Returns a percentile color-scale anchor in `0.0..=100.0`."""
    as_float = _coerce_finite_float(value, "Scale anchor percentile")
    if as_float < 0.0 or as_float > 100.0:
        msg = f"Scale anchor percentile must be in [0.0, 100.0], got {as_float!r}"
        raise ValueError(msg)
    return {"kind": "percentile", "value": as_float}


def cell_is(
    op: CellComparisonOp,
    value: int | float | str,
    *,
    tone: SemanticTone,
    mode: ToneStyleMode = "fill_and_text",
    stop_if_true: bool = False,
) -> CellCompareRuleDict:
    """Constructs a `cell_compare` rule comparing cells against a typed literal."""
    validated_op = _validate_op(op)
    validated_tone = _validate_tone(tone)
    validated_mode = _validate_mode(mode)
    validated_stop = _validate_bool(stop_if_true, "stop_if_true")
    threshold = _coerce_raw_threshold(value, validated_op)

    style: DiscreteFormatStyleDict = {"tone": validated_tone, "mode": validated_mode}
    rule: CellCompareRuleDict = {
        "kind": "cell_compare",
        "op": validated_op,
        "value": threshold,
        "style": style,
    }
    if validated_stop:
        rule["stop_if_true"] = True
    return rule


@overload
def color_scale(
    palette: Literal["sequential"],
    *,
    direction: ScaleDirection = "high_is_good",
    min: ScaleAnchorDict | None = None,
    mid: None = None,
    max: ScaleAnchorDict | None = None,
) -> TwoColorScaleRuleDict: ...


@overload
def color_scale(
    palette: Literal["diverging"] = "diverging",
    *,
    direction: ScaleDirection = "high_is_good",
    min: ScaleAnchorDict | None = None,
    mid: ScaleAnchorDict | None = None,
    max: ScaleAnchorDict | None = None,
) -> ThreeColorScaleRuleDict: ...


def color_scale(
    palette: ColorScalePalette = "diverging",
    *,
    direction: ScaleDirection = "high_is_good",
    min: ScaleAnchorDict | None = None,
    mid: ScaleAnchorDict | None = None,
    max: ScaleAnchorDict | None = None,
) -> TwoColorScaleRuleDict | ThreeColorScaleRuleDict:
    """Constructs a two-color (`sequential`) or three-color (`diverging`) heatmap rule."""
    validated_palette = _validate_palette(palette)
    validated_direction = _validate_direction(direction)
    resolved_min = lowest() if min is None else _validate_anchor_for_slot(min, "min")
    resolved_max = highest() if max is None else _validate_anchor_for_slot(max, "max")

    if validated_palette == "sequential":
        if mid is not None:
            raise ValueError("Sequential (two-color) scale does not accept 'mid'")
        _validate_anchor_pair("min", resolved_min, "max", resolved_max)
        return {
            "kind": "two_color_scale",
            "direction": validated_direction,
            "min": resolved_min,
            "max": resolved_max,
        }

    resolved_mid = percentile(50) if mid is None else _validate_anchor_for_slot(mid, "mid")
    _validate_anchor_pair("min", resolved_min, "mid", resolved_mid)
    _validate_anchor_pair("mid", resolved_mid, "max", resolved_max)
    _validate_anchor_pair("min", resolved_min, "max", resolved_max)
    return {
        "kind": "three_color_scale",
        "direction": validated_direction,
        "min": resolved_min,
        "mid": resolved_mid,
        "max": resolved_max,
    }


def _validate_threshold_dict(value: object, op: CellComparisonOp) -> ThresholdValueDict:
    if not isinstance(value, Mapping):
        msg = (
            "cell_compare 'value' must be a tagged ThresholdValue dict "
            f"({{'kind': 'number' | 'text', 'value': ...}}), got {type(value).__name__}"
        )
        raise TypeError(msg)
    mapping = cast(Mapping[object, object], value)
    _reject_unknown_keys(mapping, _ALLOWED_THRESHOLD_KEYS, "threshold")
    kind = mapping.get("kind")
    if "value" not in mapping:
        raise ValueError("ThresholdValue requires 'value'")
    raw_val = mapping["value"]
    if kind == "number":
        return {"kind": "number", "value": _coerce_finite_float(raw_val, "Number threshold value")}
    if kind == "text":
        if not isinstance(raw_val, str):
            msg = f"Text threshold 'value' must be a str, got {type(raw_val).__name__}"
            raise TypeError(msg)
        return _validate_text_threshold_str(raw_val, op)
    msg = f"Invalid threshold kind {kind!r}; expected 'number' or 'text'"
    raise ValueError(msg)


def _validate_style_dict(style: object) -> DiscreteFormatStyleDict:
    if not isinstance(style, Mapping):
        msg = f"cell_compare 'style' must be a dict, got {type(style).__name__}"
        raise TypeError(msg)
    mapping = cast(Mapping[object, object], style)
    _reject_unknown_keys(mapping, _ALLOWED_STYLE_KEYS, "conditional format style")
    if "tone" not in mapping:
        raise ValueError("Conditional format style requires 'tone'")
    validated_tone = _validate_tone(mapping["tone"])
    out: DiscreteFormatStyleDict = {"tone": validated_tone}
    if "mode" in mapping:
        out["mode"] = _validate_mode(mapping["mode"])
    return out


def validate_rule(rule: object) -> ConditionalFormatRuleDict:
    """Validates and deep-clones a conditional formatting rule dictionary."""
    if not isinstance(rule, Mapping):
        msg = f"Conditional format 'rule' must be a dict, got {type(rule).__name__}"
        raise TypeError(msg)

    mapping = cast(Mapping[object, object], rule)
    kind = mapping.get("kind")
    if not isinstance(kind, str):
        raise ValueError("Conditional format rule requires a string 'kind'")

    if kind == "cell_compare":
        _reject_unknown_keys(mapping, _ALLOWED_CELL_COMPARE_KEYS, "cell_compare rule")
        if "op" not in mapping:
            raise ValueError("cell_compare rule requires 'op'")
        if "value" not in mapping:
            raise ValueError("cell_compare rule requires 'value'")
        if "style" not in mapping:
            raise ValueError("cell_compare rule requires 'style'")
        validated_op = _validate_op(mapping["op"])
        validated_value = _validate_threshold_dict(mapping["value"], validated_op)
        validated_style = _validate_style_dict(mapping["style"])
        out_cell: CellCompareRuleDict = {
            "kind": "cell_compare",
            "op": validated_op,
            "value": validated_value,
            "style": validated_style,
        }
        if "stop_if_true" in mapping:
            stop = _validate_bool(mapping["stop_if_true"], "stop_if_true")
            if stop:
                out_cell["stop_if_true"] = True
        return out_cell

    if kind == "two_color_scale":
        _reject_unknown_keys(mapping, _ALLOWED_TWO_COLOR_KEYS, "two_color_scale rule")
        if "min" not in mapping:
            raise ValueError("two_color_scale rule requires 'min'")
        if "max" not in mapping:
            raise ValueError("two_color_scale rule requires 'max'")
        resolved_min = _validate_anchor_for_slot(mapping["min"], "min")
        resolved_max = _validate_anchor_for_slot(mapping["max"], "max")
        _validate_anchor_pair("min", resolved_min, "max", resolved_max)
        out_two: TwoColorScaleRuleDict = {
            "kind": "two_color_scale",
            "min": resolved_min,
            "max": resolved_max,
        }
        if "direction" in mapping:
            out_two["direction"] = _validate_direction(mapping["direction"])
        return out_two

    if kind == "three_color_scale":
        _reject_unknown_keys(mapping, _ALLOWED_THREE_COLOR_KEYS, "three_color_scale rule")
        if "min" not in mapping:
            raise ValueError("three_color_scale rule requires 'min'")
        if "mid" not in mapping:
            raise ValueError("three_color_scale rule requires 'mid'")
        if "max" not in mapping:
            raise ValueError("three_color_scale rule requires 'max'")
        resolved_min = _validate_anchor_for_slot(mapping["min"], "min")
        resolved_mid = _validate_anchor_for_slot(mapping["mid"], "mid")
        resolved_max = _validate_anchor_for_slot(mapping["max"], "max")
        _validate_anchor_pair("min", resolved_min, "mid", resolved_mid)
        _validate_anchor_pair("mid", resolved_mid, "max", resolved_max)
        _validate_anchor_pair("min", resolved_min, "max", resolved_max)
        out_three: ThreeColorScaleRuleDict = {
            "kind": "three_color_scale",
            "min": resolved_min,
            "mid": resolved_mid,
            "max": resolved_max,
        }
        if "direction" in mapping:
            out_three["direction"] = _validate_direction(mapping["direction"])
        return out_three

    msg = (
        f"Invalid conditional format rule kind {kind!r}; "
        "expected 'cell_compare', 'two_color_scale', or 'three_color_scale'"
    )
    raise ValueError(msg)


__all__ = [
    "MAX_EXCEL_FORMULA_STRING_UTF16",
    "cell_is",
    "color_scale",
    "highest",
    "lowest",
    "number",
    "percentile",
]
