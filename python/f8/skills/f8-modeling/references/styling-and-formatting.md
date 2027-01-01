# Styling and Formatting Reference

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
| `None` (default) | `None`             | `0..=14`            | No                  | `"1,250"` / `"(12.5)"` / `"0"`                   | See default format notes      |

- `None` with `decimals`: Uses the `"number"` mask for both in-memory formatting and `.xlsx` emission.
- `None` without `decimals` (in-memory): Renders up to 1 decimal, trimming trailing `.0`.
- `None` without `decimals` (`.xlsx`): Emits `theme.number_formats.general` (`General_);(General);0_);@_)` default) on `measure` cells, and native Excel `General` on `descriptor` cells or when `general` is `"General"` or `""`.
- Multi-level inheritance: For 3-tier `format`, `decimals`, and `currency` precedence, same-level validation, and Tier-2 clearing, see Section 5 of `references/syntax-and-grid.md`.

### Semantic Styles (`SemanticStyle`)

- `"data"` (default): Regular font, `data_fill`, no summary borders.
- `"bold"`: Bold font only; no borders, standard fill and text precedence (preserves `input_text` on `measure` literals).
- `"subtotal"`: Bold font, `subtotal_fill` and `subtotal_text`, top border on rows, dashed left border on columns.
- `"total"`: Bold font, `total_fill` and `total_text`, thin top plus double bottom border on rows, thin left border on columns.

### Background Shades (`Shade`) and Precedence

- Values: `"none"` clears inherited row or col shade on a 0D override; `"muted"` uses `shade_muted_fill`; `"alt"` uses `shade_alt_fill`.
- Fill precedence: `highlight_fill` > `total_fill` (or shade) > `subtotal_fill` (or shade) > shade > `data_fill`.
- Font color precedence: `input_text` (`measure` literal inputs) > `highlight_text` > `total_text` > `subtotal_text` > `data_text` (`descriptor` cells) > `formula_text`.

### Currency Codes (`CurrencyCode` / `CurrencyCodeInput`)

3-letter ISO codes (builders accept `CurrencyCodeInput` and normalize to lowercase; raw `f8.compile(...)` and inspection outputs use canonical lowercase `CurrencyCode`):
`usd`, `eur`, `gbp`, `jpy`, `chf`, `cad`, `aud`, `cny`, `hkd`, `sgd`, `sek`, `nok`, `nzd`, `inr`, `brl` (plus uppercase in builders).

### Theme Resolution (`ThemeInput = Mapping[str, object] | Path | str`)

- `str` (default `"corporate_navy"`): Built-in preset name (no disk reads; unknown preset raises `SpecificationError`).
- `Path`: Reads a JSON theme file into `model.theme` (for example `Path("theme.json")`).
- Schema inspection: Scaffold or inspect the default theme schema via `f8 theme init` or `f8.default_theme()`.

### Inline Theme Validation

Inline theme mappings (`Mapping[str, object]`) validate at compile time (`SpecificationError`):

- Colors: Accepts `#RGB`, `#RRGGBB`, or `#RRGGBBAA` (plus `"none"` or `"transparent"` on palette fills).
- `conditional_formats` colors: Requires strict hex on every tone fill, tone text, and scale stop (defaults to `corporate_navy` tokens when omitted).
- Typography: Non-empty, non-whitespace `font_family` without control chars (`<= 31` UTF-16 code units) and finite font sizes in `1.0..=409.0`.
- Column widths: Finite `gutter_col_width`, `min_col_width`, and `max_col_width` in `0.5..=255.0` with `min_col_width <= max_col_width`.
- Scaling & formats: `char_width_multiplier` in `0.1..=10.0`, `col_padding` in `0.0..=255.0`, valid `{dec}` and `{sym}` templates, and default `decimals <= 14`.

## 2. Conditional Formatting (`add_conditional_format`, `cf`)

Entrypoints: `table.add_conditional_format(rows, rule, cols=None)`, `cf.cell_is(op, value, *, tone, mode="fill_and_text", stop_if_true=False)`, `cf.color_scale(palette="diverging", *, direction="high_is_good", min=None, mid=None, max=None)`, and anchor helpers `cf.lowest()`, `cf.highest()`, `cf.number(v)`, `cf.percentile(v)` (full types in `f8.cf` and `f8.types`). Runtime anchor defaults: `cf.color_scale` defaults omitted anchors to `min=cf.lowest()`, `mid=cf.percentile(50)` (for `"diverging"`), and `max=cf.highest()`.

### Target & Rule Contracts

- Measure-only targets: Rules target `role="measure"` columns only; `cols=None` selects all currently declared measure columns.
- Eager target validation: Unknown row or column IDs raise `KeyError`; duplicate IDs, `descriptor` columns, and `cols=None` on a table with no measure columns raise `ValueError`.
- `cf.cell_is` threshold types: `value` accepts finite numbers or strings and rejects `bool`; text thresholds are capped at `255` UTF-16 code units.
- `cf.cell_is` operators: Ordering ops (`greater_than`, `greater_than_or_equal`, `less_than`, `less_than_or_equal`) require finite numbers; `equal` and `not_equal` accept finite numbers or strings.
- Declaration priority: Excel evaluates rules in declaration order across `rows x cols`; set `stop_if_true=True` on stacked `cell_is` thresholds so higher bands short-circuit lower ones.
- Rule shadowing (`SpecificationError`): Fails at `compile()` when earlier `cell_is` rules mathematically subsume a later rule's full `rows x cols` target and fill/text channels.
- Shadowing scope: Accounts for `stop_if_true`, numeric union intervals (`-0.0` normalized), and Unicode case-insensitive text folding; partial overlap and `color_scale` never shadow.
- Style precedence: Matching `cell_is` and `color_scale` styles override static fill or text (including `highlight` and `shade`) while preserving weight, borders, alignment, and number formats.
- Preserving static styles: Use `mode="fill_only"` for `input_text` drivers, `mode="text_only"` for static fills, and `style="bold"` to mark base-case cells in color scales.
- Theme tokens: Reads `theme.conditional_formats`; `corporate_navy` maps `positive` green, `negative` red, `warning` amber, `neutral` gray, `diverging` red-white-green, and `sequential` white-blue (reversed for `low_is_good`).
- Anchor helpers: Pass `cf.lowest()`, `cf.highest()`, `cf.number(v)`, or `cf.percentile(v)` rather than raw numbers; `palette="sequential"` rejects `mid`.
- Anchor ordering: `lowest` is valid only on `min`, `highest` only on `max`, percentiles lie in `0..=100`, and compared same-kind anchors require `min <= mid <= max`.

### Static Target Validation

Post-Pass-4 checks validate targets against static cell types and raise `F8Error` (not `SpecificationError`):

- `cell_is`: Target static types must match the threshold (`Number` or `Text`; `Boolean` fails) and reject `None` (`ValueLiteral::Null`) to avoid Excel blank-as-zero coercion.
- Blank & error targets (`cell_is`): Narrow `cols` to exclude blank historical periods; standalone error formulas such as `NA()` remain allowed.
- `color_scale`: Requires numeric static types (`Text` and `Boolean` fail) and allows `None` and error cells, which Excel ignores natively.

### Emission & Packing Behavior

- Multi-range packing: Non-contiguous targets pack into sorted physical A1 rectangles skipping gutters, section headers, and spanned `grid` descriptor columns while sharing one color-scale distribution.
- Layer 2 presentation only: Conditional formatting never alters `CompiledModel`, `RecomputedModel`, or `TableAuditor` outputs.
- `values_only` caveat: Conditional formatting XML stays intact under `values_only=True`, but frozen runtime errors emit as literal text strings (`EmissionOptions` in `references/inspection-and-recompute.md`).
- Frozen-error matching: Under `values_only=True`, numeric `greater_than`, `greater_than_or_equal`, and `not_equal` rules can match frozen error strings in Excel, whereas live formula workbooks ignore errors.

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
