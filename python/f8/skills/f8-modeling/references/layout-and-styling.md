# Layout and Styling Reference

Table visual structure, 2D `Band`/`Lane` sheet placement, `auto` vs. `grid` layout contracts, `PrintSetup`/`HeaderFooter` page setup, formatting presets, semantic styles, shades, currencies, themes, and conditional formatting.

## 1. Table Structure, Banners, and Spacing

```python
table.add_section_header(title: str, indent: int | None = None, note: str | None = None) -> Table
table.add_row_gutter() -> Table
table.add_column_gutter() -> Table
```

- Section headers & gutters:
  - `add_section_header`: Consumes 1 physical row at the table's start column with section-header styling, optional `indent` and `note`, and zero calculation cells.
  - `add_row_gutter` / `add_column_gutter`: Consumes 1 blank physical row or narrow column (`gutter_col_width=2.0` default) with zero calculation cells. Row formatting continues across column gutters; row gutters stay blank.
  - Gutters and section headers are skipped by vector formulas, `prev`/`next` offsets, and `set_cells` `slice(...)` selectors; formula `start..end` slices cannot cross them (`ReferenceResolutionError`).
- Title banners, subtitles & collapsing:
  - `title`: Non-empty (non-whitespace) `title` emits a banner spanning from the table's start column to the sheet's rightmost column in the last lane of any band, or to that lane's rightmost column in non-last lanes. Subtitles, headers, section headers, body borders, and widths stay bounded to the table's own columns.
  - `subtitle`: Single `str` or `Sequence[str]` (normalized to `table.subtitles: list[str]`), emitting 1 row per entry beneath `title` (empty/whitespace entries raise `SpecificationError`; pass `None` or `[]` to omit). Any `title` or `subtitle` inserts a 1-row blank buffer before headers/body; blank `title` with no `subtitle` omits both banner and buffer.
  - `collapsible=True`: Groups rows below the table's first physical row in an Excel outline with summary symbols above. Valid only in single-lane bands (`len(band.lanes) == 1`, single or vertically stacked tables); multi-lane bands raise `SpecificationError` at compile time.
- Table dimensions & Excel string bounds (`SpecificationError`): Every table must declare at least one data column (`role="measure"` or `"descriptor"`) and at least one data row (gutter-only or section-header-only tables are rejected). Emitted table strings (`title`, `subtitles`, column `group`/`headers`, section-header `title`, and cell string literals) are capped at `32,767` UTF-16 code units; cell and section-header `note` strings are capped at `32,713` UTF-16 code units.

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
  - Compile-time error (`SpecificationError`): `collapsible=True` tables placed inside multi-lane bands (Section 1).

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

## 5. Formats, Styles, Shades, Currencies, and Themes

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

## 6. Conditional Formatting (`add_conditional_format`, `cf`)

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
- `values_only` caveat: Conditional formatting XML is preserved under `values_only=True`; because frozen runtime errors emit as literal text strings (see `EmissionOptions` in `references/auditing-and-repair.md`), numeric `greater_than`, `greater_than_or_equal`, and `not_equal` rules can match frozen error strings in Excel even though live formula workbooks ignore error cells.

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
