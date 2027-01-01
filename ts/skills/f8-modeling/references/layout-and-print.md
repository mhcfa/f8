# Layout and Print Reference

Table visual structure, 2D `BandInput`/`LaneInput` sheet placement, `auto` vs. `grid` layout contracts, and `SheetPrintSpecInput`/`HeaderFooterInput` page setup.

## 1. Table Structure, Banners, and Spacing

```ts
table.addSectionHeader(title: string, options?: { indent?: number; note?: string }): this
table.addRowGutter(): this
table.addColumnGutter(): this
```

- Section headers & gutters:
  - `addSectionHeader`: Consumes 1 physical row at the table's start column with section-header styling, optional `indent` and `note`, and zero calculation cells.
  - `addRowGutter` / `addColumnGutter`: Consumes 1 blank physical row or narrow column (`gutter_col_width = 2.0` default) with zero calculation cells. Row formatting continues across column gutters; row gutters stay blank (for formula slice contiguity and offset/selector skipping across gutters and section headers, see `references/syntax-and-grid.md`).
- Title banners, subtitles & collapsing:
  - `title`: Non-empty (non-whitespace) `title` emits a banner spanning from the table's start column to the sheet's rightmost column in the last lane of any band, or to that lane's rightmost column in non-last lanes. Subtitles, headers, section headers, body borders, and widths stay bounded to the table's own columns.
  - `subtitle`: Single `string` or `readonly string[]` (normalized to `table.subtitles: readonly string[]`), emitting 1 row per entry beneath `title` (empty/whitespace entries throw `SpecificationError`; omit or pass `[]` when unused). Any `title` or `subtitle` inserts a 1-row blank buffer before headers/body; blank `title` with no `subtitle` omits both banner and buffer.
  - `collapsible: true`: Groups rows below the table's first physical row in an Excel outline with summary symbols above. Valid only in single-lane bands (`band.lanes.length === 1`, single or vertically stacked tables); multi-lane bands throw `SpecificationError` at compile time.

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
