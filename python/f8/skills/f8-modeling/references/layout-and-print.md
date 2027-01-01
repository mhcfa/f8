# Layout and Print Reference

Table visual structure, 2D `Band`/`Lane` sheet placement, `auto` vs. `grid` layout contracts, and `PrintSetup`/`HeaderFooter` page setup.

## 1. Table Structure, Banners, and Spacing

```python
table.add_section_header(title: str, indent: int | None = None, note: str | None = None) -> Table
table.add_row_gutter() -> Table
table.add_column_gutter() -> Table
```

- Section headers & gutters:
  - `add_section_header`: Consumes 1 physical row at the table's start column with section-header styling, optional `indent` and `note`, and zero calculation cells.
  - `add_row_gutter` / `add_column_gutter`: Consumes 1 blank physical row or narrow column (`gutter_col_width=2.0` default) with zero calculation cells. Row formatting continues across column gutters; row gutters stay blank (for formula slice contiguity and offset/selector skipping across gutters and section headers, see `references/syntax-and-grid.md`).
- Title banners, subtitles & collapsing:
  - `title`: Non-empty (non-whitespace) `title` emits a banner spanning from the table's start column to the sheet's rightmost column in the last lane of any band, or to that lane's rightmost column in non-last lanes. Subtitles, headers, section headers, body borders, and widths stay bounded to the table's own columns.
  - `subtitle`: Single `str` or `Sequence[str]` (normalized to `table.subtitles: list[str]`), emitting 1 row per entry beneath `title` (empty/whitespace entries raise `SpecificationError`; pass `None` or `[]` to omit). Any `title` or `subtitle` inserts a 1-row blank buffer before headers/body; blank `title` with no `subtitle` omits both banner and buffer.
  - `collapsible=True`: Groups rows below the table's first physical row in an Excel outline with summary symbols above. Valid only in single-lane bands (`len(band.lanes) == 1`, single or vertically stacked tables); multi-lane bands raise `SpecificationError` at compile time.

## 2. 2D Worksheet Placement (`Band`, `Lane`, `set_bands`)

```python
type TableRef = str | Table
type LaneItem = Lane | TableRef
type BandItem = Band | TableRef

lane = f8.Lane(tables: Sequence[TableRef], *, table_gap: int | None = None)
band = f8.Band(
    lanes: Sequence[LaneItem],
    *,
    gap: int | None = None,
    lane_gap: int | None = None,
    page_break_before: bool = False,
)
sheet.set_bands(bands: Sequence[BandItem]) -> Sheet
```

- Canvas & defaults: Row 1 and Column A are reserved blank margins; Band `0` starts at `B2`. Without `set_bands`, each table gets its own 1-lane, 1-table vertical band in `add_table` order. Default spacing: `gap=2` rows between bands, `lane_gap=1` column between lanes, `table_gap=2` rows between tables in a lane.
- Bare `TableRef` shorthand: Pass a `Table` or `str` ID directly in `set_bands([...])` for a 1-table band or inside `Band([...])` for a 1-table lane (`Band([left, right])`, `Band([Lane([tl, bl]), tr])`, `Band([card], gap=1)`). Multi-table vertical lanes require explicit `Lane([...])` (nested sequences are rejected).
- Non-overlap & ordering: Tables cannot overlap; each lane's width is the max end column across its tables, shifting subsequent lanes right automatically. Compiled outputs (`summary()`, `inspect_sheet()`, `to_markdown()`, and canonical tie-breaking in `diagnostics()` / `errors()`) follow `bands -> lanes -> tables` order.
- Validation:
  - Enforces exact partition of all tables on the sheet (re-validated on `__f8_spec__` if `add_table` follows `set_bands`); `set_bands([])` is valid on an empty sheet, and calling `set_bands` again replaces the layout.
  - Eager builder errors (`ValueError` / `TypeError`): Empty `Band`/`Lane`, bare `str`/`Table` where a sequence is expected, negative/`bool`/non-int gaps, unused gaps (`gap` on Band `0`, `lane_gap` on 1-lane band, `table_gap` on 1-table lane), foreign/duplicate/missing tables, and `page_break_before=True` on Band `0`.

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

- `layout="auto"` (default):
  - Sizes each physical column independently to the widest header or data value across all tables spanning it (clamped between theme `min_col_width` and `max_col_width`, defaults `12.0..75.0`; `group` banners excluded from single-column width). Column A and gutter/gap-only columns use `gutter_col_width` (`2.0`).
  - Text cells wider than `max_col_width` or containing `\n`/`\r`, and multiline column headers or `group` banners (`\n`/`\r`), size to their widest line and enable text wrap; Excel auto-fits row heights.
- `layout="grid"` (optional `col_width` in `1.0..=255.0`, defaults to `theme.metrics.min_col_width`):
  - Assigns one uniform width `W` to every physical column covered by any data column, widening `W` above base `col_width` to fit the widest measure or non-text descriptor cell (ignoring `max_col_width`; Column A and gutter/gap-only columns keep `gutter_col_width`).
  - If base `col_width` is outside `1.0..=255.0` (for example, omitting `col_width` when `theme.metrics.min_col_width < 1.0`) or computed `W` exceeds `255.0`, compilation fails with `SpecificationError` (never clamped).
  - Descriptor overflow spans: `descriptor` columns auto-span contiguous physical columns (`>= 1`) with zero merged cells. Anchor cells remain in the first column (preserving vertical `XLOOKUP`/`XMATCH`/`INDEX` slices and contiguous `measure` ranges), while blank runway cells carry continuous fills and horizontal summary borders (`subtotal`/`total`) and place right borders on the final column.
  - Leading descriptor alignment: Lanes finalize left-to-right; tables sharing `(lane_idx, start_col)` with at least one leading `descriptor` before their first `measure` column align their leading descriptor block (excluding trailing `add_column_gutter()` spacers). Descriptor-only tables skip alignment; span growth shifts subsequent lanes right automatically.
  - Hard `grid` constraints (`SpecificationError`): Text wrapping is disabled, `\n`/`\r` line breaks are forbidden in data cells, column `headers`, and `group` banners, and every non-empty `measure` column header must fit within static base `col_width`.
- Character width (UAX #11): Column sizing, wrapping, `grid` spans/header checks, and `to_markdown("layout")` measure East Asian wide/fullwidth characters (CJK ideographs, fullwidth punctuation) as width `2` and narrow/ambiguous characters as `1`.

## 4. Print Setup and Page Breaks (`PrintSetup`, `HeaderFooter`)

```python
hf = f8.HeaderFooter(left: str | None = None, center: str | None = None, right: str | None = None)
ps = f8.PrintSetup(
    paper_size: PaperSize | None = None,               # "a4" | "letter"
    orientation: PageOrientation | None = None,        # "landscape" (default) | "portrait"
    fit: PrintFitMode | None = None,                   # "fit_width" (default) | "fit_page"
    center_horizontally: bool | None = None,           # True (default)
    header: HeaderFooter | HeaderFooterDict | Literal["none"] | None = None,
    footer: HeaderFooter | HeaderFooterDict | Literal["none"] | None = None,
)
```

- Opt-in page setup: Omit `print` to leave Excel page setup untouched. When enabled, sets `normal` view, hides print gridlines, applies fixed print margins, and auto-trims `Print_Area` to exclude the blank Col A / Row 1 margin (`B2:<last_col><last_row>`; omitted on empty sheets). Preserved identically under `values_only=True`.
- Required & default fields: `paper_size` (`"a4" | "letter"`) is required on the resolved sheet config (no regional default). Defaults: `orientation="landscape"`, `fit="fit_width"` (`1 x auto`; `"fit_page"` is `1 x 1`), `center_horizontally=True`.
- Headers & footers:
  - `HeaderFooter` / `HeaderFooterDict` requires at least one of `left`, `center`, `right`. Placeholders: `{page}`, `{pages}`, `{sheet}`, `{model}`, `{date}`, plus `{{`/`}}` for literal braces (`&` is auto-escaped).
  - Excel Online caveat: `{date}` emits Excel `&D`; Desktop Excel evaluates it, whereas Excel Online PDF export omits `&D`; inline a static date string if targeting Excel Online.
  - Validation (`SpecificationError`): Rejects unknown/unmatched `{...}`, control chars (including inside `{model}`), post-expansion empty/whitespace zones, the 8 case-sensitive `rust_xlsxwriter` macro tokens (`&[Page]`, `&[Pages]`, `&[Date]`, `&[Time]`, `&[Tab]`, `&[File]`, `&[Path]`, `&[Picture]`), `theme.typography.font_family` containing `"`, `,`, or `&` (stricter than general theme validation), and compiled header or footer strings exceeding `255` UTF-16 code units (including per-zone `&L`/`&C`/`&R` and `&8&KRRGGBB&"<font>,Regular"` prefixes).
- Workbook-to-sheet cascade:
  - `Model(..., print=...)` accepts `PrintSetup | SheetPrintDict | None` to set defaults (requires `paper_size`; rejects `"none"` on `header`/`footer`).
  - On `add_sheet(..., print=...)` / `Sheet(..., model=model, print=...)`, `None` inherits `model.print`, `"none"` disables printing on that sheet, and a `PrintSetup` or `SheetPrintOverrideDict` shallow-merges fields (detached `Sheet` instances without `model` have no inherited base print config).
  - Overriding `header`/`footer` replaces that section wholesale; `header="none"` / `footer="none"` clears an inherited section. Unknown dict keys raise `ValueError` in builders and `SpecificationError` in raw `f8.compile()`.
- Page breaks: `Band(..., page_break_before=True)` inserts a manual horizontal page break before Band `b > 0` (capped at `1,023` breaks per worksheet, else `SpecificationError`). Valid only when sheet `print` is enabled with `fit="fit_width"` (rejected on Band `0`, without `print`, or with `fit="fit_page"`). On vertically stacked sheets, switch to `set_bands` with bare `TableRef` + `Band([tbl], page_break_before=True)`:

```python
sheet.set_bands(
    [
        income_stmt,  # Band 0
        f8.Band([balance_sheet], page_break_before=True),
        f8.Band([cash_flow], page_break_before=True),
    ]
)
```
