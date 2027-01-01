# Styling and Formatting Reference

Formatting presets, semantic styles, background shades, currency codes, theme resolution and validation, and conditional formatting (`cf`).

## 1. Formats, Styles, Shades, Currencies, and Themes

### Format Presets (`FormatPreset`)

| Preset           | Default `decimals` | Supports `decimals` | Supports `currency` | In-memory sample (`+` / `-` / `0`)               | Excel / scaling note          |
| :--------------- | :----------------- | :------------------ | :------------------ | :----------------------------------------------- | :---------------------------- |
| `"currency"`     | `0`                | `0..=14`            | Yes (default `usd`) | `"$1,250"` / `"($1,250)"` / `"$0"`               | Zero displays `-`             |
| `"number"`       | `0`                | `0..=14`            | No                  | `"1,250"` / `"(1,250)"` / `"0"`                  | Zero displays `-`             |
| `"percentage"`   | `1`                | `0..=14`            | No                  | `0.15` -> `"15.0%"` / `"(15.0%)"` / `"0.0%"`     | Scaled `100x`; zero is `-`    |
| `"multiple"`     | `1`                | `0..=14`            | No                  | `"12.5x"` / `"(12.5x)"` / `"0.0x"`               | Zero displays `-`             |
| `"basis_points"` | `0`                | `0..=14`            | No                  | `150` -> `"150 bps"` / `"(150 bps)"` / `"0 bps"` | Unscaled; zero is `-`         |
| `"integer"`      | `None`             | No                  | No                  | `"2024"` / `"(2024)"` / `"0"`                    | Zero displays `-`             |
| `"date"`         | `None`             | No                  | No                  | `45657` -> `"2024-12-31"`                        | Excel serial (`yyyy-mm-dd_)`) |
| `"text"`         | `None`             | No                  | No                  | `"Sample"`                                       | Text mask (`@_)`)             |
| `None` (default) | `None`             | `0..=14`            | No                  | `"1,250"` / `"(12.5)"` / `"0"`                   | See default format note below |

- Default (`None`) format behavior: With explicit `decimals`, both in-memory formatting and `.xlsx` emission use the `"number"` mask. Without `decimals`, in-memory formatting renders up to 1 decimal (trimming `.0`), while `.xlsx` emits `theme.number_formats.general` (`General_);(General);0_);@_)` by default) on `measure` cells and native Excel `General` on `descriptor` cells (or when a custom theme sets `general` to `"General"`/`""`).
- Multi-level inheritance & validation: For 3-tier `format`/`decimals`/`currency` precedence, same-level validation, and Tier-2 inheritance-clearing rules, see Section 5 of `references/syntax-and-grid.md`.

### Semantic Styles (`SemanticStyle`)

- `"data"` (default): Regular font, `data_fill`, no summary borders.
- `"bold"`: Bold font only; no borders, standard fill/text precedence (preserves `input_text` on `measure` literals).
- `"subtotal"`: Bold font, `subtotal_fill`/`subtotal_text`, top border on rows, dashed left border on columns.
- `"total"`: Bold font, `total_fill`/`total_text`, thin top + double bottom border on rows, thin left border on columns.

### Background Shades (`Shade`) and Precedence

- Values: `"none"` (clears inherited row/col shade on a 0D override), `"muted"` (`shade_muted_fill`), `"alt"` (`shade_alt_fill`).
- Fill precedence: `highlight_fill` > `total_fill` (or shade) > `subtotal_fill` (or shade) > shade > `data_fill`.
- Font color precedence: `input_text` (`measure` literal inputs) > `highlight_text` > `total_text` > `subtotal_text` > `data_text` (`descriptor` cells) > `formula_text`.

### Currency Codes (`CurrencyCode` / `CurrencyCodeInput`)

3-letter ISO codes (builders accept `CurrencyCodeInput` and normalize to lowercase; raw `f8.compile(...)` and inspection outputs use canonical lowercase `CurrencyCode`):
`usd`, `eur`, `gbp`, `jpy`, `chf`, `cad`, `aud`, `cny`, `hkd`, `sgd`, `sek`, `nok`, `nzd`, `inr`, `brl` (plus uppercase in builders).

### Theme Resolution (`ThemeInput = Mapping[str, object] | Path | str`)

- `str` (default `"corporate_navy"`): Built-in preset name (does not read disk; unknown preset raises `SpecificationError`).
- `Path` (e.g. `Path("theme.json")`): Reads JSON theme file into `model.theme`. Scaffold or inspect the default schema via `f8 theme init` or `f8.default_theme()`.
- `Mapping[str, object]` (inline theme dict validation, `SpecificationError`):
  - Colors: `#RGB`, `#RRGGBB`, or `#RRGGBBAA` (plus `"none"`/`"transparent"` on palette fills); `conditional_formats` requires strict hex on every tone fill, tone text, and scale stop (defaults to `corporate_navy` tokens when omitted).
  - Typography: Non-empty, non-whitespace `font_family` without control chars (`<= 31` UTF-16 code units), finite Excel-safe font sizes in `1.0..=409.0`.
  - Metrics & formats: Finite widths (`gutter_col_width`, `min_col_width`, `max_col_width`) in `0.5..=255.0` with `min_col_width <= max_col_width`, `char_width_multiplier` in `0.1..=10.0`, `col_padding` in `0.0..=255.0`, valid `{dec}`/`{sym}` templates, and default `decimals <= 14`.

## 2. Conditional Formatting (`add_conditional_format`, `cf`)

```python
from f8 import cf

table.add_conditional_format(
    rows: AxisSelector,
    rule: ConditionalFormatRuleInput,
    cols: AxisSelector | None = None,
) -> Table

cf.cell_is(
    op: CellComparisonOp,           # "equal" | "not_equal" | "greater_than" | "greater_than_or_equal" | "less_than" | "less_than_or_equal"
    value: int | float | str,       # rejects bool; ordering ops require numbers; text capped at 255 UTF-16 units
    *,
    tone: SemanticTone,             # "positive" | "negative" | "warning" | "neutral"
    mode: ToneStyleMode = "fill_and_text",  # "fill_and_text" | "fill_only" | "text_only"
    stop_if_true: bool = False,
)

cf.color_scale(
    palette: Literal["diverging", "sequential"] = "diverging",
    *,
    direction: ScaleDirection = "high_is_good",  # "high_is_good" | "low_is_good"
    min: ScaleAnchorDict | None = None,          # default cf.lowest()
    mid: ScaleAnchorDict | None = None,          # diverging only; default cf.percentile(50)
    max: ScaleAnchorDict | None = None,          # default cf.highest()
)
# Anchor helpers: cf.lowest(), cf.highest(), cf.number(v), cf.percentile(v)
```

### Target & Rule Contracts

- Measure-only targets: Rules target `role="measure"` columns only (`cols=None` selects all currently declared measure columns). Unknown row/column IDs raise `KeyError`; duplicate IDs, `descriptor` columns, and `cols=None` on a table with no measure columns raise `ValueError` eagerly.
- Declaration priority & shadowing:
  - Excel evaluates rules in declaration order across `rows x cols`; set `stop_if_true=True` on stacked `cell_is` thresholds so higher-priority bands short-circuit lower ones.
  - Any `cell_is` rule whose full `rows x cols` target set and emitted style channels (`fill`, `text`) are mathematically subsumed by earlier `cell_is` rules fails at `compile()` with `SpecificationError` (accounting for `stop_if_true`, numeric union intervals with `-0.0` normalization, and Unicode case-insensitive text folding; partial cell overlap and `color_scale` rules do not trigger shadowing).
- Style modes & precedence: Matching `cell_is` channels and `color_scale` fills override static cell fill or text color (including `highlight` and `shade`) while preserving font weight, borders, alignment, and number formats. Use `mode="fill_only"` to preserve blue `input_text` on driver cells, `mode="text_only"` to preserve static fills, and `style="bold"` to mark a sensitivity table's base-case cell inside a color scale.
- Theme tokens: Rules read `theme.conditional_formats`. In `corporate_navy`, tones map to `positive` green, `negative` red, `warning` amber, and `neutral` gray; `high_is_good` scales run red-white-green (`diverging`) and white-blue (`sequential`), reversed for `low_is_good`.
- Anchor rules: Pass explicit `cf.lowest()`, `cf.highest()`, `cf.number(v)`, or `cf.percentile(v)` anchors rather than raw numbers. `palette="sequential"` rejects `mid`, `lowest` is valid only on `min`, `highest` only on `max`, percentiles must lie in `0..=100`, and compared same-kind anchors must satisfy `min <= mid <= max`.

### Compile-Time Typing & Emission Behavior

- Static target validation (`F8Error`, not `SpecificationError`): Post-Pass-4 validation checks targets against static cell types.
  - `cell_is`: Requires every target cell's static type to match the threshold type (`Number` or `Text`; `Boolean` targets fail) and rejects `None` (`ValueLiteral::Null`) cells to avoid Excel's blank-as-zero coercion. Narrow `cols` to exclude blank historical periods; standalone error formulas such as `NA()` are allowed.
  - `color_scale`: Requires numeric static types (`Text` and `Boolean` fail) and allows `None` and error cells, which Excel ignores natively.
- Multi-range packing: Non-contiguous target selections pack into sorted physical A1 rectangles skipping gutters, section headers, and intervening spanned `grid` descriptor columns while keeping one shared distribution for color scales.
- Layer 2 presentation only: Conditional formatting never alters `CompiledModel`, `RecomputedModel`, or `TableAuditor` outputs.
- `values_only` caveat: Conditional formatting XML is preserved under `values_only=True`; because frozen runtime errors emit as literal text strings (see `EmissionOptions` in `references/inspection-and-recompute.md`), numeric `greater_than`, `greater_than_or_equal`, and `not_equal` rules can match frozen error strings in Excel even though live formula workbooks ignore error cells.

```python
table.add_conditional_format(
    "dscr",
    cf.cell_is("less_than", 1.15, tone="negative", mode="fill_only", stop_if_true=True),
    cols=["2026E", "2027E"],
)
table.add_conditional_format(
    slice("row_low", "row_high"),
    cf.color_scale("diverging", direction="low_is_good", mid=cf.number(0.0)),
)
```
