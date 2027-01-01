# Layout and Print Reference

## 1. Table Structure, Banners, and Spacing

Entrypoints: `table.add_section_header(title, indent=None, note=None)`, `table.add_row_gutter()`, and `table.add_column_gutter()` (`f8.builder`).

### Section Headers & Gutters

- `add_section_header`: Consumes 1 physical row at the table's start column with section-header styling, optional `indent` and `note`, and zero calculation cells.
- `add_row_gutter` & `add_column_gutter`: Consume 1 blank physical row or narrow column (`gutter_col_width=2.0` default) with zero calculation cells.
- Gutter styling: Row formatting continues across column gutters while row gutters stay blank (see `references/syntax-and-grid.md` for slice contiguity and selector skipping).

### Title Banners, Subtitles & Collapsing

- `title` banner: Non-whitespace `title` spans from the table's start column to the sheet's rightmost column in the last lane, or that lane's rightmost column otherwise.
- Table-bounded chrome: Subtitles, headers, section headers, body borders, and widths stay bounded to the table's own columns.
- `subtitle`: `str` or `Sequence[str]` (normalized to `table.subtitles`) emitting 1 row per entry beneath `title`; empty or whitespace entries raise `SpecificationError` (`None` or `[]`).
- Banner buffer: Any `title` or `subtitle` inserts a 1-row blank buffer before headers or body; blank `title` with no `subtitle` omits both banner and buffer.
- `collapsible=True`: Groups rows below the table's first physical row in an Excel outline with summary symbols above.
- `collapsible` restriction (`SpecificationError`): Valid only in single-lane bands (`len(band.lanes) == 1`, single or vertically stacked tables); multi-lane bands fail at compile.

## 2. 2D Worksheet Placement (`Band`, `Lane`, `set_bands`)

Entrypoints: `sheet.set_bands(bands)` with `f8.Band(...)` and `f8.Lane(...)` (`TableRef`, `LaneItem`, and `BandItem` in `f8.builder`).

### Canvas, Shorthand & Ordering

- Canvas margins: Row 1 and Column A are reserved blank margins, so Band `0` starts at `B2`.
- Default vertical bands: Without `set_bands`, each table gets its own 1-lane, 1-table vertical band in `add_table` order.
- Default spacing: `gap=2` rows between bands, `lane_gap=1` column between lanes, and `table_gap=2` rows between tables in a lane.
- Bare `TableRef` shorthand: Pass a `Table` or ID directly in `set_bands` for a 1-table band or inside `Band([...])` for a 1-table lane.
- Multi-table lanes: Vertical multi-table lanes require explicit `Lane([...])` objects because nested sequences are rejected.
- Non-overlap: Tables cannot overlap; each lane's width is the max end column across its tables, shifting subsequent lanes right automatically.
- Compiled order: `summary()`, `inspect_sheet()`, `to_markdown()`, and canonical tie-breaking in `diagnostics()` and `errors()` follow `bands -> lanes -> tables` order.

### Band Partition & Validation

- Partition contract: `set_bands` enforces an exact partition of all sheet tables, re-validated on `__f8_spec__` if `add_table` runs later.
- Replacing or clearing bands: `set_bands([])` is valid on an empty sheet, and calling `set_bands` again replaces the prior layout.
- Eager structure errors (`ValueError` / `TypeError`): Empty `Band` or `Lane`, bare `str` or `Table` where a sequence is expected, and foreign, duplicate, or missing tables.
- Eager gap errors (`ValueError` / `TypeError`): Negative, `bool`, or non-int gaps, and unused gaps (`gap` on Band `0`, `lane_gap` on 1-lane band, `table_gap` on 1-table lane).

```python
sheet.set_bands(
    [
        f8.Band([f8.Lane([tl, bl]), tr], lane_gap=1),
        timeline,  # bare TableRef shorthand for a 1-table band
    ]
)
```

## 3. Sheet Layout Modes (`auto` vs. `grid`)

Selected on `model.add_sheet(..., layout="auto" | "grid", col_width=...)`:

### `auto` Mode (Default)

- Column sizing: Sizes each physical column independently to the widest header or data value across spanning tables, clamped to `min_col_width..max_col_width` (defaults `12.0..75.0`).
- Exclusions & gutters: `group` banners are excluded from single-column sizing; Column A and gutter-only or gap-only columns use `gutter_col_width` (`2.0`).
- Text wrapping: Text over `max_col_width` or with `\n` or `\r`, plus multiline headers and `group` banners, wraps to its widest line while Excel auto-fits heights.

### `grid` Mode

- Uniform width: Assigns one width `W` to every physical column covered by any data column, starting from optional `col_width` (defaults to `theme.metrics.min_col_width`).
- Widening & gutters: Widens `W` above base `col_width` to fit the widest measure or non-text descriptor (ignoring `max_col_width`); Col A and gutter/gap-only cols keep `gutter_col_width`.
- Width bounds (`SpecificationError`, never clamped): Fails if base `col_width` falls outside `1.0..=255.0` (such as omitting `col_width` when `theme.metrics.min_col_width < 1.0`) or computed `W` exceeds `255.0`.
- Descriptor overflow spans: `descriptor` columns auto-span `>= 1` contiguous physical columns with zero merged cells.
- Anchor preservation: Spanned anchor cells stay in the first column so vertical `XLOOKUP`, `XMATCH`, `INDEX`, and `measure` ranges remain contiguous.
- Spanned runway styling: Blank runway cells carry continuous fills and horizontal `subtotal` or `total` borders, placing right borders on the final spanned column.
- Leading descriptor alignment: Lanes finalize left-to-right, aligning leading `descriptor` blocks (excluding trailing `add_column_gutter()` spacers) for tables sharing `(lane_idx, start_col)` before their first `measure` column.
- Alignment exclusions: Descriptor-only tables skip leading-block alignment, and span growth shifts subsequent lanes right automatically.
- Line-break ban (`SpecificationError`): Text wrap is disabled, and `\n` or `\r` is forbidden in data cells, column `headers`, and `group` banners.
- Header width check (`SpecificationError`): Every non-empty `measure` column header must fit within static base `col_width`.

### Character Width (UAX #11)

- East Asian width: Sizing, wrapping, `grid` checks, and `to_markdown("layout")` count East Asian wide/fullwidth chars (CJK, fullwidth punctuation) as `2` and narrow/ambiguous chars as `1`.

## 4. Print Setup and Page Breaks (`PrintSetup`, `HeaderFooter`)

Entrypoints: `f8.PrintSetup` and `f8.HeaderFooter` (or `SheetPrintDict`, `SheetPrintOverrideDict`, `HeaderFooterDict`) via `Model(..., print=...)` or `add_sheet(..., print=...)` (`f8.builder`, `f8.types`).

### Defaults & Page Area

- Opt-in setup: Omit `print` to leave Excel page setup untouched; print configuration is preserved identically under `values_only=True`.
- Active setup: Sets `normal` view, hides print gridlines, applies fixed margins, and trims `Print_Area` to `B2:<last_col><last_row>` (omitted on empty sheets).
- Required `paper_size`: Resolved sheet print config requires `paper_size` (`"a4" | "letter"`) with no regional default.
- Print defaults: `orientation="landscape"`, `fit="fit_width"` (`1 x auto`; `"fit_page"` is `1 x 1`), and `center_horizontally=True`.

### Headers & Footers

- Zones & escaping: `HeaderFooter` / `HeaderFooterDict` requires at least one of `left`, `center`, or `right`; `&` is auto-escaped.
- Placeholders: Supports `{page}`, `{pages}`, `{sheet}`, `{model}`, `{date}`, plus `{{` and `}}` for literal braces.
- Excel Online caveat: `{date}` emits Excel `&D`, which Desktop Excel evaluates but Excel Online PDF export omits; inline a static date when targeting Excel Online.
- Token validation (`SpecificationError`): Rejects unknown or unmatched `{...}`, control chars (including inside `{model}`), post-expansion empty or whitespace zones, and `theme.typography.font_family` containing `"`, `,`, or `&`.
- Forbidden macros (`SpecificationError`): Rejects the 8 case-sensitive `rust_xlsxwriter` tokens `&[Page]`, `&[Pages]`, `&[Date]`, `&[Time]`, `&[Tab]`, `&[File]`, `&[Path]`, and `&[Picture]`.
- Length cap (`SpecificationError`): Compiled header or footer strings cannot exceed `255` UTF-16 code units, including per-zone `&L`, `&C`, `&R`, and `&8&KRRGGBB&"<font>,Regular"` prefixes.

### Workbook-to-Sheet Cascade

- Workbook defaults: `Model(..., print=...)` accepts `PrintSetup | SheetPrintDict | None` (requires `paper_size` and rejects `"none"` on `header` or `footer`).
- Sheet overrides: On `add_sheet(..., print=...)` or `Sheet(..., model=model, print=...)`, `None` inherits `model.print`, `"none"` disables printing, and a `PrintSetup` or `SheetPrintOverrideDict` shallow-merges fields.
- Detached sheets: Standalone `Sheet(..., print=...)` instances without `model` have no inherited base print config.
- Section clearing: Overriding `header` or `footer` replaces that section wholesale; `"none"` clears an inherited section.
- Unknown print keys: Raise `ValueError` in builders and `SpecificationError` in raw `f8.compile()`.

### Page Breaks

- Band breaks: `Band(..., page_break_before=True)` inserts a horizontal page break before Band `b > 0`, capped at `1,023` breaks per sheet (`SpecificationError`).
- Eligibility: Requires sheet `print` with `fit="fit_width"`; Band `0` raises `ValueError` eagerly in `set_bands`, while missing `print` or `fit="fit_page"` raises `SpecificationError` at compile.
- Vertical sheets: Switch to `set_bands` with bare `TableRef` plus `Band([tbl], page_break_before=True)`:

```python
sheet.set_bands(
    [
        income_stmt,  # Band 0
        f8.Band([balance_sheet], page_break_before=True),
        f8.Band([cash_flow], page_break_before=True),
    ]
)
```
