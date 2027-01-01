# Layout and Print Reference

## 1. Table Structure, Banners, and Spacing

Entrypoints: `table.addSectionHeader(title, { indent?, note? })`, `table.addRowGutter()`, and `table.addColumnGutter()` (`f8-engine` `.d.ts`).

### Section Headers & Gutters

- `addSectionHeader`: Consumes 1 physical row at the table's start column with section-header styling, optional `indent` and `note`, and zero calculation cells.
- `addRowGutter` & `addColumnGutter`: Consume 1 blank physical row or narrow column (`gutter_col_width = 2.0` default) with zero calculation cells.
- Gutter styling: Row formatting continues across column gutters while row gutters stay blank (see `references/syntax-and-grid.md` for slice contiguity and selector skipping).

### Title Banners, Subtitles & Collapsing

- `title` banner: Non-whitespace `title` spans from the table's start column to the sheet's rightmost column in the last lane, or that lane's rightmost column otherwise.
- Table-bounded chrome: Subtitles, headers, section headers, body borders, and widths stay bounded to the table's own columns.
- `subtitle`: String or `readonly string[]` (normalized to `table.subtitles`) emitting 1 row per entry beneath `title`; empty or whitespace entries throw `SpecificationError` (omit or `[]`).
- Banner buffer: Any `title` or `subtitle` inserts a 1-row blank buffer before headers or body; blank `title` with no `subtitle` omits both banner and buffer.
- `collapsible: true`: Groups rows below the table's first physical row in an Excel outline with summary symbols above.
- `collapsible` restriction (`SpecificationError`): Valid only in single-lane bands (`band.lanes.length === 1`, single or vertically stacked tables); multi-lane bands fail at compile.

## 2. 2D Worksheet Placement (`BandInput`, `LaneInput`, `setBands`)

Entrypoint: `sheet.setBands(bands)` (`BandInput`, `LaneInput`, `BandInputItem`, `LaneInputItem`, and `TableRef` in `f8-engine` `.d.ts`).

### Canvas, Shorthand & Ordering

- Canvas margins: Row 1 and Column A are reserved blank margins, so Band `0` starts at `B2`.
- Default vertical bands: Without `setBands`, each table gets its own 1-lane, 1-table vertical band in `addTable` order.
- Default spacing: `gap = 2` rows between bands, `laneGap = 1` column between lanes, and `tableGap = 2` rows between tables in a lane.
- Bare `TableRef` shorthand: Pass a `Table` or ID directly in `setBands` for a 1-table band or inside `lanes` for a 1-table lane.
- Multi-table lanes: Vertical multi-table lanes require explicit `{ tables: [...] }` objects because nested arrays are rejected.
- Non-overlap: Tables cannot overlap; each lane's width is the max end column across its tables, shifting subsequent lanes right automatically.
- Compiled order: `summary()`, `inspectSheet()`, `toMarkdown()`, and canonical tie-breaking in `diagnostics()` and `errors()` follow `bands -> lanes -> tables` order.

### Band Partition & Validation

- Partition contract: `setBands` enforces an exact partition of all sheet tables, re-validated on `toSpec()` if `addTable` runs later.
- Replacing or clearing bands: `setBands([])` is valid on an empty sheet, and calling `setBands` again replaces the prior layout.
- Eager structure errors (`Error`): Empty `lanes` or `tables`, nested arrays or invalid items, and foreign, duplicate, or missing tables.
- Eager gap errors (`Error`): Negative or non-integer gaps, and unused gaps (`gap` on Band `0`, `laneGap` on 1-lane band, `tableGap` on 1-table lane).

```ts
sheet.setBands([
  { lanes: [{ tables: [tl, bl] }, tr], laneGap: 1 },
  timeline, // bare TableRef shorthand for a 1-table band
])
```

## 3. Sheet Layout Modes (`auto` vs. `grid`)

Selected on `model.addSheet(name, { layout: "auto" | "grid", colWidth })`:

### `auto` Mode (Default)

- Column sizing: Sizes each physical column independently to the widest header or data value across spanning tables, clamped to `min_col_width..max_col_width` (defaults `12.0..75.0`).
- Exclusions & gutters: `group` banners are excluded from single-column sizing; Column A and gutter-only or gap-only columns use `gutter_col_width` (`2.0`).
- Text wrapping: Text over `max_col_width` or with `\n` or `\r`, plus multiline headers and `group` banners, wraps to its widest line while Excel auto-fits heights.

### `grid` Mode

- Uniform width: Assigns one width `W` to every physical column covered by any data column, starting from optional `colWidth` (defaults to `theme.metrics.min_col_width`).
- Widening & gutters: Widens `W` above base `colWidth` to fit the widest measure or non-text descriptor (ignoring `max_col_width`); Col A and gutter/gap-only cols keep `gutter_col_width`.
- Width bounds (`SpecificationError`, never clamped): Fails if base `colWidth` falls outside `1..=255` (such as omitting `colWidth` when `theme.metrics.min_col_width < 1.0`) or computed `W` exceeds `255`.
- Descriptor overflow spans: `descriptor` columns auto-span `>= 1` contiguous physical columns with zero merged cells.
- Anchor preservation: Spanned anchor cells stay in the first column so vertical `XLOOKUP`, `XMATCH`, `INDEX`, and `measure` ranges remain contiguous.
- Spanned runway styling: Blank runway cells carry continuous fills and horizontal `subtotal` or `total` borders, placing right borders on the final spanned column.
- Leading descriptor alignment: Lanes finalize left-to-right, aligning leading `descriptor` blocks (excluding trailing `addColumnGutter()` spacers) for tables sharing `(laneIndex, startCol)` before their first `measure` column.
- Alignment exclusions: Descriptor-only tables skip leading-block alignment, and span growth shifts subsequent lanes right automatically.
- Line-break ban (`SpecificationError`): Text wrap is disabled, and `\n` or `\r` is forbidden in data cells, column `headers`, and `group` banners.
- Header width check (`SpecificationError`): Every non-empty `measure` column header must fit within static base `colWidth`.

### Character Width (UAX #11)

- East Asian width: Sizing, wrapping, `grid` checks, and `toMarkdown("layout")` count East Asian wide/fullwidth chars (CJK, fullwidth punctuation) as `2` and narrow/ambiguous chars as `1`.

## 4. Print Setup and Page Breaks (`SheetPrintSpecInput`, `HeaderFooterInput`)

Entrypoints: `SheetPrintSpecInput`, `SheetPrintOverrideInput`, and `HeaderFooterInput` via `new Model({ print })` or `addSheet(name, { print })` (`f8-engine` `.d.ts`).

### Defaults & Page Area

- Opt-in setup: Omit `print` to leave Excel page setup untouched; print configuration is preserved identically under `valuesOnly: true`.
- Active setup: Sets `normal` view, hides print gridlines, applies fixed margins, and trims `Print_Area` to `B2:<last_col><last_row>` (omitted on empty sheets).
- Required `paperSize`: Resolved sheet print config requires `paperSize` (`"a4" | "letter"`) with no regional default.
- Print defaults: `orientation: "landscape"`, `fit: "fit_width"` (`1 x auto`; `"fit_page"` is `1 x 1`), and `centerHorizontally: true`.

### Headers & Footers

- Zones & escaping: `HeaderFooterInput` requires at least one of `left`, `center`, or `right`; `&` is auto-escaped.
- Placeholders: Supports `{page}`, `{pages}`, `{sheet}`, `{model}`, `{date}`, plus `{{` and `}}` for literal braces.
- Excel Online caveat: `{date}` emits Excel `&D`, which Desktop Excel evaluates but Excel Online PDF export omits; inline a static date when targeting Excel Online.
- Token validation (`SpecificationError`): Rejects unknown or unmatched `{...}`, control chars (including inside `{model}`), post-expansion empty or whitespace zones, and `theme.typography.font_family` containing `"`, `,`, or `&`.
- Forbidden macros (`SpecificationError`): Rejects the 8 case-sensitive `rust_xlsxwriter` tokens `&[Page]`, `&[Pages]`, `&[Date]`, `&[Time]`, `&[Tab]`, `&[File]`, `&[Path]`, and `&[Picture]`.
- Length cap (`SpecificationError`): Compiled header or footer strings cannot exceed `255` UTF-16 code units, including per-zone `&L`, `&C`, `&R`, and `&8&KRRGGBB&"<font>,Regular"` prefixes.

### Workbook-to-Sheet Cascade

- Workbook defaults: `new Model({ print })` accepts `SheetPrintSpecInput` (requires `paperSize` and rejects `"none"` on `header` or `footer`).
- Sheet overrides: On `addSheet(name, { print })` or `new Sheet(name, { model, print })`, omitted/`undefined` inherits `model.print`, `"none"` disables printing, and an override shallow-merges fields.
- Detached sheets: Standalone `new Sheet(name, { print })` instances without `model` have no inherited base print config.
- Section clearing: Overriding `header` or `footer` replaces that section wholesale; `"none"` clears an inherited section.
- Unknown print keys: Throw `Error` in builders and `SpecificationError` in raw `compile()`.

### Page Breaks

- Band breaks: `{ lanes: [...], pageBreakBefore: true }` inserts a horizontal page break before Band `b > 0`, capped at `1,023` breaks per sheet (`SpecificationError`).
- Eligibility: Requires sheet `print` with `fit: "fit_width"`; Band `0` throws `Error` eagerly in `setBands`, while missing `print` or `fit: "fit_page"` throws `SpecificationError` at compile.
- Vertical sheets: Switch to `setBands` with bare `TableRef` plus `{ lanes: [tbl], pageBreakBefore: true }`:

```ts
sheet.setBands([
  incomeStmt, // Band 0
  { lanes: [balanceSheet], pageBreakBefore: true },
  { lanes: [cashFlow], pageBreakBefore: true },
])
```
