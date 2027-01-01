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
| `"integer"`      | `null`             | No                  | No                  | `"2024"` / `"(2024)"` / `"0"`                    | Zero displays `-`             |
| `"date"`         | `null`             | No                  | No                  | `45657` -> `"2024-12-31"`                        | Excel serial (`yyyy-mm-dd_)`) |
| `"text"`         | `null`             | No                  | No                  | `"Sample"`                                       | Text mask (`@_)`)             |
| `null` (default) | `null`             | `0..=14`            | No                  | `"1,250"` / `"(12.5)"` / `"0"`                   | See default format note below |

- Default (`null`) format behavior: With explicit `decimals`, both in-memory formatting and `.xlsx` emission use the `"number"` mask. Without `decimals`, in-memory formatting renders up to 1 decimal (trimming `.0`), while `.xlsx` emits `theme.number_formats.general` (`General_);(General);0_);@_)` by default) on `measure` cells and native Excel `General` on `descriptor` cells (or when a custom theme sets `general` to `"General"`/`""`).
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

3-letter ISO codes (builders accept `CurrencyCodeInput` and normalize to lowercase; raw `compile(...)` and inspection outputs use canonical lowercase `CurrencyCode`):
`usd`, `eur`, `gbp`, `jpy`, `chf`, `cad`, `aud`, `cny`, `hkd`, `sgd`, `sek`, `nok`, `nzd`, `inr`, `brl` (plus uppercase in builders).

### Theme Resolution (`ThemeInput = string | Readonly<Record<string, unknown>> | URL`)

- `string` (default `"corporate_navy"`): Built-in preset name (does not read disk; unknown preset throws `SpecificationError`).
- `URL` (e.g. `pathToFileURL("theme.json")` or `new URL("./theme.json", import.meta.url)`): Reads JSON theme file via `node:fs` into `model.theme`. Scaffold or inspect the default schema via `f8 theme init` or `defaultTheme()`.
- `Readonly<Record<string, unknown>>` (inline theme object validation, `SpecificationError`):
  - Colors: `#RGB`, `#RRGGBB`, or `#RRGGBBAA` (plus `"none"`/`"transparent"` on palette fills); `conditional_formats` requires strict hex on every tone fill, tone text, and scale stop (defaults to `corporate_navy` tokens when omitted).
  - Typography: Non-empty, non-whitespace `font_family` without control chars (`<= 31` UTF-16 code units), finite Excel-safe font sizes in `1.0..=409.0`.
  - Metrics & formats: Finite widths (`gutter_col_width`, `min_col_width`, `max_col_width`) in `0.5..=255.0` with `min_col_width <= max_col_width`, `char_width_multiplier` in `0.1..=10.0`, `col_padding` in `0.0..=255.0`, valid `{dec}`/`{sym}` templates, and default `decimals <= 14`.

## 2. Conditional Formatting (`addConditionalFormat`, `cf`)

```ts
import { cf } from "f8-engine"

table.addConditionalFormat({
  rows: AxisSelector,
  cols?: AxisSelector, // defaults to all currently declared measure columns
  rule: ConditionalFormatRuleInput,
}): this

cf.cellIs(
  op: CellComparisonOp, // "equal" | "not_equal" | "greater_than" | "greater_than_or_equal" | "less_than" | "less_than_or_equal"
  value: number | string, // rejects boolean; ordering ops require numbers; text capped at 255 UTF-16 units
  options: {
    readonly tone: SemanticTone // "positive" | "negative" | "warning" | "neutral"
    readonly mode?: ToneStyleMode // "fill_and_text" (default) | "fill_only" | "text_only"
    readonly stopIfTrue?: boolean // default false
  },
)

cf.colorScale(options?: {
  readonly palette?: "diverging" | "sequential" // default "diverging"
  readonly direction?: ScaleDirection // "high_is_good" (default) | "low_is_good"
  readonly min?: ScaleAnchorInput // default cf.lowest()
  readonly mid?: ScaleAnchorInput // diverging only; default cf.percentile(50)
  readonly max?: ScaleAnchorInput // default cf.highest()
})
// Anchor helpers: cf.lowest(), cf.highest(), cf.number(v), cf.percentile(v)
```

### Target & Rule Contracts

- Measure-only targets: Rules target `role: "measure"` columns only (omitting `cols` selects all currently declared measure columns). Unknown or duplicate row/column IDs, `descriptor` columns, and omitting `cols` on a table with no measure columns throw `Error` eagerly.
- Declaration priority & shadowing:
  - Excel evaluates rules in declaration order across `rows x cols`; set `stopIfTrue: true` on stacked `cellIs` thresholds so higher-priority bands short-circuit lower ones.
  - Any `cellIs` rule whose full `rows x cols` target set and emitted style channels (`fill`, `text`) are mathematically subsumed by earlier `cellIs` rules fails at `compile()` with `SpecificationError` (accounting for `stopIfTrue`, numeric union intervals with `-0.0` normalization, and Unicode case-insensitive text folding; partial cell overlap and `colorScale` rules do not trigger shadowing).
- Style modes & precedence: Matching `cellIs` channels and `colorScale` fills override static cell fill or text color (including `highlight` and `shade`) while preserving font weight, borders, alignment, and number formats. Use `mode: "fill_only"` to preserve blue `input_text` on driver cells, `mode: "text_only"` to preserve static fills, and `style: "bold"` to mark a sensitivity table's base-case cell inside a color scale.
- Theme tokens: Rules read `theme.conditional_formats`. In `corporate_navy`, tones map to `positive` green, `negative` red, `warning` amber, and `neutral` gray; `high_is_good` scales run red-white-green (`diverging`) and white-blue (`sequential`), reversed for `low_is_good`.
- Anchor rules: Pass explicit `cf.lowest()`, `cf.highest()`, `cf.number(v)`, or `cf.percentile(v)` anchors rather than raw numbers. `palette: "sequential"` rejects `mid`, `lowest` is valid only on `min`, `highest` only on `max`, percentiles must lie in `0..=100`, and compared same-kind anchors must satisfy `min <= mid <= max`.
- Raw `compile()` inputs: `TableSpecInput.conditionalFormats` and `stopIfTrue` normalize to `conditional_formats` and `stop_if_true` automatically while enum literals and `theme.json` keys stay `snake_case`.

### Compile-Time Typing & Emission Behavior

- Static target validation (`F8Error`, not `SpecificationError`): Post-Pass-4 validation checks targets against static cell types.
  - `cellIs`: Requires every target cell's static type to match the threshold type (`Number` or `Text`; `Boolean` targets fail) and rejects `null` (`ValueLiteral::Null`) cells to avoid Excel's blank-as-zero coercion. Narrow `cols` to exclude blank historical periods; standalone error formulas such as `NA()` are allowed.
  - `colorScale`: Requires numeric static types (`Text` and `Boolean` fail) and allows `null` and error cells, which Excel ignores natively.
- Multi-range packing: Non-contiguous target selections pack into sorted physical A1 rectangles skipping gutters, section headers, and intervening spanned `grid` descriptor columns while keeping one shared distribution for color scales.
- Layer 2 presentation only: Conditional formatting never alters `CompiledModel`, `RecomputedModel`, or `TableAuditor` outputs.
- `valuesOnly` caveat: Conditional formatting XML is preserved under `valuesOnly: true`; because frozen runtime errors emit as literal text strings (see `EmissionOptions` in `references/inspection-and-recompute.md`), numeric `greater_than`, `greater_than_or_equal`, and `not_equal` rules can match frozen error strings in Excel even though live formula workbooks ignore error cells.

```ts
table.addConditionalFormat({
  rows: "dscr",
  cols: ["2026E", "2027E"],
  rule: cf.cellIs("less_than", 1.15, {
    tone: "negative",
    mode: "fill_only",
    stopIfTrue: true,
  }),
})
table.addConditionalFormat({
  rows: { start: "row_low", stop: "row_high" },
  rule: cf.colorScale({
    palette: "diverging",
    direction: "low_is_good",
    mid: cf.number(0),
  }),
})
```
