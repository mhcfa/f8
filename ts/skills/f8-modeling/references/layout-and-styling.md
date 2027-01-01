# Layout and Styling Reference

Table visual structure, 2D `BandInput`/`LaneInput` sheet placement, `auto` vs. `grid` layout contracts, `SheetPrintSpecInput`/`HeaderFooterInput` page setup, formatting presets, semantic styles, shades, currencies, themes, and conditional formatting.

## 1. Table Structure, Banners, and Spacing

```ts
table.addSectionHeader(title: string, options?: { indent?: number; note?: string }): this
table.addRowGutter(): this
table.addColumnGutter(): this
```

- Section headers & gutters:
  - `addSectionHeader`: Consumes 1 physical row at the table's start column with section-header styling, optional `indent` and `note`, and zero calculation cells.
  - `addRowGutter` / `addColumnGutter`: Consumes 1 blank physical row or narrow column (`gutter_col_width = 2.0` default) with zero calculation cells. Row formatting continues across column gutters; row gutters stay blank.
  - Gutters and section headers are skipped by vector formulas, `prev`/`next` offsets, and `setCells` `AxisSlice` selectors; formula `start..end` slices cannot cross them (`ReferenceResolutionError`).
- Title banners, subtitles & collapsing:
  - `title`: Non-empty (non-whitespace) `title` emits a banner spanning from the table's start column to the sheet's rightmost column in the last lane of any band, or to that lane's rightmost column in non-last lanes. Subtitles, headers, section headers, body borders, and widths stay bounded to the table's own columns.
  - `subtitle`: Single `string` or `readonly string[]` (normalized to `table.subtitles: readonly string[]`), emitting 1 row per entry beneath `title` (empty/whitespace entries throw `SpecificationError`; omit or pass `[]` when unused). Any `title` or `subtitle` inserts a 1-row blank buffer before headers/body; blank `title` with no `subtitle` omits both banner and buffer.
  - `collapsible: true`: Groups rows below the table's first physical row in an Excel outline with summary symbols above. Valid only in single-lane bands (`band.lanes.length === 1`, single or vertically stacked tables); multi-lane bands throw `SpecificationError` at compile time.
- Table dimensions & Excel string bounds (`SpecificationError`): Every table must declare at least one data column (`role: "measure"` or `"descriptor"`) and at least one data row (gutter-only or section-header-only tables are rejected). Emitted table strings (`title`, `subtitles`, column `group`/`headers`, section-header `title`, and cell string literals) are capped at `32,767` UTF-16 code units; cell and section-header `note` strings are capped at `32,713` UTF-16 code units.

## 2. 2D Worksheet Placement (`BandInput`, `LaneInput`, `setBands`)

```ts
export type TableRef = string | Table
export interface LaneInput { readonly tables: readonly TableRef[]; readonly tableGap?: number }
export type LaneInputItem = LaneInput | TableRef
export interface BandInput {
  readonly lanes: readonly LaneInputItem[]
  readonly gap?: number
  readonly laneGap?: number
  readonly pageBreakBefore?: boolean
}
export type BandInputItem = BandInput | TableRef

sheet.setBands(bands: readonly BandInputItem[]): this
```

- Canvas & defaults: Row 1 and Column A are reserved blank margins; Band `0` starts at `B2`. Without `setBands`, each table gets its own 1-lane, 1-table vertical band in `addTable` order. Default spacing: `gap = 2` rows between bands, `laneGap = 1` column between lanes, `tableGap = 2` rows between tables in a lane.
- Bare `TableRef` shorthand: Pass a `Table` or `string` ID directly in `setBands([...])` for a 1-table band or inside `lanes: [...]` for a 1-table lane (`{ lanes: [left, right] }`, `{ lanes: [{ tables: [tl, bl] }, tr] }`, `{ lanes: [card], gap: 1 }`). Multi-table vertical lanes require explicit `{ tables: [...] }` objects (nested `TableRef[]` arrays are rejected).
- Non-overlap & ordering: Tables cannot overlap; each lane's width is the max end column across its tables, shifting subsequent lanes right automatically. Compiled outputs (`summary()`, `inspectSheet()`, `toMarkdown()`, and canonical tie-breaking in `diagnostics()` / `errors()`) follow `bands -> lanes -> tables` order.
- Validation:
  - Enforces exact partition of all tables on the sheet (re-validated on `toSpec()` if `addTable` follows `setBands`); `setBands([])` is valid on an empty sheet, and calling `setBands` again replaces the layout.
  - Eager builder errors (`Error`): Empty `lanes`/`tables`, nested arrays or invalid items, negative/non-integer gaps, unused gaps (`gap` on Band `0`, `laneGap` on 1-lane band, `tableGap` on 1-table lane), foreign/duplicate/missing tables, and `pageBreakBefore: true` on Band `0`.
  - Compile-time error (`SpecificationError`): `collapsible: true` tables placed inside multi-lane bands (Section 1).

```ts
sheet.setBands([
  { lanes: [{ tables: [tl, bl] }, tr], laneGap: 1 },
  timeline, // bare TableRef shorthand for a 1-table band
])
```

## 3. Sheet Layout Modes (`auto` vs. `grid`)

Selected on `model.addSheet(name, { layout: "auto" | "grid", colWidth })`:

- `layout: "auto"` (default):
  - Sizes each physical column independently to the widest header or data value across all tables spanning it (clamped between theme `min_col_width` and `max_col_width`, defaults `12.0..75.0`; `group` banners excluded from single-column width). Column A and gutter/gap-only columns use `gutter_col_width` (`2.0`).
  - Text cells wider than `max_col_width` or containing `\n`/`\r`, and multiline column headers or `group` banners (`\n`/`\r`), size to their widest line and enable text wrap; Excel auto-fits row heights.
- `layout: "grid"` (optional `colWidth` in `1..=255`, defaults to `theme.metrics.min_col_width`):
  - Assigns one uniform width `W` to every physical column covered by any data column, widening `W` above base `colWidth` to fit the widest measure or non-text descriptor cell (ignoring `max_col_width`; Column A and gutter/gap-only columns keep `gutter_col_width`).
  - If base `colWidth` is outside `1..=255` (for example, omitting `colWidth` when `theme.metrics.min_col_width < 1.0`) or computed `W` exceeds `255`, compilation fails with `SpecificationError` (never clamped).
  - Descriptor overflow spans: `descriptor` columns auto-span contiguous physical columns (`>= 1`) with zero merged cells. Anchor cells remain in the first column (preserving vertical `XLOOKUP`/`XMATCH`/`INDEX` slices and contiguous `measure` ranges), while blank runway cells carry continuous fills and horizontal summary borders (`subtotal`/`total`) and place right borders on the final column.
  - Leading descriptor alignment: Lanes finalize left-to-right; tables sharing `(laneIndex, startCol)` with at least one leading `descriptor` before their first `measure` column align their leading descriptor block (excluding trailing `addColumnGutter()` spacers). Descriptor-only tables skip alignment; span growth shifts subsequent lanes right automatically.
  - Hard `grid` constraints (`SpecificationError`): Text wrapping is disabled, `\n`/`\r` line breaks are forbidden in data cells, column `headers`, and `group` banners, and every non-empty `measure` column header must fit within static base `colWidth`.
- Character width (UAX #11): Column sizing, wrapping, `grid` spans/header checks, and `toMarkdown({ detail: "layout" })` measure East Asian wide/fullwidth characters (CJK ideographs, fullwidth punctuation) as width `2` and narrow/ambiguous characters as `1`.

## 4. Print Setup and Page Breaks (`SheetPrintSpecInput`, `HeaderFooterInput`)

```ts
export interface HeaderFooterInput {
  readonly left?: string
  readonly center?: string
  readonly right?: string
}
export interface SheetPrintSpecInput {
  readonly paperSize: PaperSize // "a4" | "letter"
  readonly orientation?: PageOrientation // "landscape" (default) | "portrait"
  readonly fit?: PrintFitMode // "fit_width" (default) | "fit_page"
  readonly centerHorizontally?: boolean // default true
  readonly header?: HeaderFooterInput
  readonly footer?: HeaderFooterInput
}
export interface SheetPrintOverrideInput {
  readonly paperSize?: PaperSize
  readonly orientation?: PageOrientation
  readonly fit?: PrintFitMode
  readonly centerHorizontally?: boolean
  readonly header?: HeaderFooterInput | "none"
  readonly footer?: HeaderFooterInput | "none"
}
```

- Opt-in page setup: Omit `print` to leave Excel page setup untouched. When enabled, sets `normal` view, hides print gridlines, applies fixed print margins, and auto-trims `Print_Area` to exclude the blank Col A / Row 1 margin (`B2:<last_col><last_row>`; omitted on empty sheets). Preserved identically under `valuesOnly: true`.
- Required & default fields: `paperSize` (`"a4" | "letter"`) is required on the resolved sheet config (no regional default). Defaults: `orientation: "landscape"`, `fit: "fit_width"` (`1 x auto`; `"fit_page"` is `1 x 1`), `centerHorizontally: true`.
- Headers & footers:
  - `HeaderFooterInput` requires at least one of `left`, `center`, `right`. Placeholders: `{page}`, `{pages}`, `{sheet}`, `{model}`, `{date}`, plus `{{`/`}}` for literal braces (`&` is auto-escaped).
  - Excel Online caveat: `{date}` emits Excel `&D`; Desktop Excel evaluates it, whereas Excel Online PDF export omits `&D`; inline a static date string if targeting Excel Online.
  - Validation (`SpecificationError`): Rejects unknown/unmatched `{...}`, control chars (including inside `{model}`), post-expansion empty/whitespace zones, the 8 case-sensitive `rust_xlsxwriter` macro tokens (`&[Page]`, `&[Pages]`, `&[Date]`, `&[Time]`, `&[Tab]`, `&[File]`, `&[Path]`, `&[Picture]`), `theme.typography.font_family` containing `"`, `,`, or `&` (stricter than general theme validation), and compiled header or footer strings exceeding `255` UTF-16 code units (including per-zone `&L`/`&C`/`&R` and `&8&KRRGGBB&"<font>,Regular"` prefixes).
- Workbook-to-sheet cascade:
  - `new Model({ print })` accepts `SheetPrintSpecInput` to set defaults (requires `paperSize`; rejects `"none"` on `header`/`footer`).
  - On `model.addSheet(name, { print })` / `new Sheet(name, { model, print })`, omitted/`undefined` inherits `model.print`, `"none"` disables printing on that sheet, and a `SheetPrintOverrideInput` shallow-merges fields (detached `Sheet` instances without `model` have no inherited base print config).
  - Overriding `header`/`footer` replaces that section wholesale; `header: "none"` / `footer: "none"` clears an inherited section. Unknown keys throw `Error` in builders and `SpecificationError` in raw `compile()`.
- Page breaks: `{ lanes: [...], pageBreakBefore: true }` inserts a manual horizontal page break before Band `b > 0` (capped at `1,023` breaks per worksheet, else `SpecificationError`). Valid only when sheet `print` is enabled with `fit: "fit_width"` (rejected on Band `0`, without `print`, or with `fit: "fit_page"`). On vertically stacked sheets, switch to `setBands` with bare `TableRef` + `{ lanes: [tbl], pageBreakBefore: true }`:

```ts
sheet.setBands([
  incomeStmt, // Band 0
  { lanes: [balanceSheet], pageBreakBefore: true },
  { lanes: [cashFlow], pageBreakBefore: true },
])
```

## 5. Formats, Styles, Shades, Currencies, and Themes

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

## 6. Conditional Formatting (`addConditionalFormat`, `cf`)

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
- `valuesOnly` caveat: Conditional formatting XML is preserved under `valuesOnly: true`; because frozen runtime errors emit as literal text strings (see `EmissionOptions` in `references/auditing-and-repair.md`), numeric `greater_than`, `greater_than_or_equal`, and `not_equal` rules can match frozen error strings in Excel even though live formula workbooks ignore error cells.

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
