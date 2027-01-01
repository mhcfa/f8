# Inspection, Recompute, and Emission Reference

Post-compile inspection, whole-workbook Markdown, incremental recomputation (`RecomputedModel`), `TableAuditor` exports, `EmissionOptions`, and `f8.types` inspection schema quirks.

## 1. `CompiledModel` Inspection API

```python
compiled = model.compile()
```

- Diagnostics & error triage: For `check()`, `diagnostics()`, `errors()`, `has_errors()`, `unreferenced_inputs()`, all 16 `DiagnosticCode`s, and the `F8Error` hierarchy, see `references/diagnostics-and-errors.md`.
- `summary() -> ModelSummary`: Hierarchical counts and base diagnostic rollups (excluding opt-in `UNREFERENCED_INPUT`):
  - `ModelSummary`: `total_measure_inputs`, `total_formula_cells`, `total_descriptor_cells`, `total_empty_cells`, `error_count`, `root_error_count`, `warning_count`, `diagnostics_by_code`.
  - `SheetSummary`: `name`, `tables`, `total_cells` (no per-sheet disjoint breakdown).
  - `TableSummary`: `measure_inputs`, `formula_cells`, `descriptor_cells`, `empty_cells`.
- `to_markdown(detail: ModelMarkdownDetail = "values", *, sheets: Sequence[str] | None = None, tables: Sequence[str] | None = None, show_ids: bool = True) -> str`: Whole-workbook GFM overview (see Section 2).
- `table(table: str) -> TableAuditor`: High-level 2D table wrapper for lookups and exports (see Section 4).
- `value(target: str, row: str | None = None, col: str | None = None) -> CellScalarValue`: Unboxed scalar (`float | str | bool | None`, or Excel error string `"#DIV/0!"`, etc.).
- `num(target: str, row: str | None = None, col: str | None = None) -> float`: Numeric `float` (`TypeError` if text, `bool`, `None`, or error).
- `formatted(target: str, row: str | None = None, col: str | None = None, *, unit: str = "") -> str`: Formatted display string. Optional `unit` suffixes finite non-date numbers inside negative accounting parens, such as `"($115.0M)"`.
- `inspect_cell(target: str, row: str | None = None, col: str | None = None) -> CellInspection`: Full cell record (values, formulas, formatting, direct precedents/dependents).
- `inspect_table(table: str) -> TableInspection`: Raw 2D table inspection dict (includes `TableCellInfo.note` and section-header `RowInspection.note`).
- `inspect_sheet(sheet: str) -> SheetInspection`: Physical worksheet grid, bounding box, and column widths.
- `precedents_of(target: str, row: str | None = None, col: str | None = None, recursive: bool | None = None, *, max_depth: int | None = None, format: DependencyTraceFormat = "tree") -> DependencyTree`: Upstream precedent trace (`format="tree" | "flat"`, full-DAG `transitive_count`, node `depth`, `formula_expr`, `truncation`).
  - Traversal depth: Omitting both `recursive` and `max_depth` defaults to depth `1` (direct neighbors); passing `max_depth` alone traverses transitively up to that hop limit without requiring `recursive=True`; passing `recursive=True` without `max_depth` traverses unbounded.
- `dependents_of(target: str, row: str | None = None, col: str | None = None, recursive: bool | None = None, *, max_depth: int | None = None, format: DependencyTraceFormat = "tree") -> DependencyTree`: Downstream dependent trace (same options, depth rules, and node fields as `precedents_of`).
- `recompute(overrides: CellOverrides) -> RecomputedModel`: Immutable, value-only incremental Pass 4 recompute pinning any existing literal or formula cell to a finite scalar literal (see Section 3).
- `save(path: str | Path, options: EmissionOptions | None = None) -> None`: Writes `.xlsx` to `path` (creates parent dirs; see Section 5).
- `emit_workbook(options: EmissionOptions | None = None) -> bytes`: Emits `.xlsx` as in-memory `bytes` (see Section 5).

### Coordinate Addressing

Cell methods (`value`, `num`, `formatted`, `inspect_cell`, `precedents_of`, `dependents_of`) accept either a 1-arg string (`'Table["row", "col"]'` with `\"`/`\\` escapes, shorthand `"Table['row', 'col']"`, or unquoted `'Table[row, col]'` for ASCII word IDs `[A-Za-z0-9_]+`) or 3 positional args `(table, row, col)` supporting arbitrary non-empty IDs. Missing entities or malformed strings raise `InspectionError`.

## 2. Whole-Workbook Markdown (`compiled.to_markdown`)

- Header line reports sheet, table, and disjoint cell counts plus diagnostic counts: `Sheets: S | Tables: T | Cells: N (M inputs, F formulas, D descriptors, E empty) | Errors: X | Warnings: Y`.
- `detail` modes (`ModelMarkdownDetail`; invalid mode or non-`str` raises `SpecificationError`):
  - `"values"` (default): Compact unpadded GFM tables with formatted values, bold summary rows, `"—"` for empty measure cells, and scoped `## Runtime Errors` for `severity == "error"` failures sorted roots-first.
  - `"index"`: Coordinate catalog per table (`Columns:` with roles/headers; `Rows:` with section headers, IDs, descriptor labels, and `(subtotal)`/`(total)` tags), zero measure values (`show_ids` ignored), and scoped `## Runtime Errors`.
  - `"layout"`: 2D worksheet geometry map rendered from authored `Band` -> `Lane` -> `Table` placement (`show_ids` ignored) with `## Diagnostics` rendering scoped layout/print diagnostics and hard `severity == "error"` runtime errors (omitting non-layout warnings).
    - Inline geometry flags: `!` on `fit_width` page fills `>0.95pg`, `[low scale <60%]` on heavily scaled prints, `sub:{n}({chars}ch>w)` subtitle width overflow, `title->{col} (+{n} empty)` title banner overhang, `req:{w}` demand on multi-col `grid` descriptors, `wrap:{n}` wrapped-cell counts, and `(context)` on unselected sibling tables under partial `tables` filtering.
- Filtering & annotations: `sheets`/`tables` form a strict union allowlist (`InspectionError` on unknown; invalid sequence/element type or bare `str`/`bytes`/`bytearray` raises `SpecificationError`; empty allowlist emits header only; empty sheet emits `_(no tables)_`). `show_ids=True` (`"values"` only; non-`bool` raises `SpecificationError`) appends `[id]` when display text differs case-insensitively and prepends a `Row` column on descriptor-less tables.

## 3. Incremental Recompute (`RecomputedModel`)

```python
r1 = compiled.recompute({'WaccBuild["wacc", "val"]': 0.09})
r2 = r1.recompute({("Assumptions", "margin", "2026E"): 0.25})
```

- Shared `ModelView` protocol: Both `CompiledModel` and `RecomputedModel` expose `recompute`, `value`, `num`, `formatted`, `errors`, `check`, `diagnostics`, and `has_errors` for reusable read and scenario helpers.
- Pinning & chaining:
  - Any literal or formula cell can be pinned without mutating the base `CompiledModel` or prior handles; downstream chains preserve earlier pins unless overridden again, short-circuiting no-op pins while still recording the pin barrier.
  - Value-only: Pass 5 layout (`physical_address`, `grid` widths, print scale) and Pass 6a lowered formulas (`excel_formula`) stay frozen from the base compile; `.xlsx` emission and structural inspection stay on `CompiledModel`. For multi-scenario workbooks, compile each scenario freshly and run `check()` to catch layout or scale changes (`PRINT_LOW_SCALE`, `GRID_MEASURE_TEXT_INFLATION`).
- `CheckReport` drill-downs: `recomputed.check().to_markdown()` renders `to_markdown("layout")` and `unreferenced_inputs` next-action snippets for the base `CompiledModel`, while `diagnostics` runs on either view.
- Override validation (`CellOverrides`):
  - Accepts `dict` or `collections.abc.Mapping` (sequences raise `SpecificationError`) keyed by `CellCoordinateKey` (`str` coordinate or 3-tuple `(table, row, col)`).
  - Values must be `float | int | str | bool | None` (`bool` binds as `Boolean`, never `Number`). Non-finite or overflowing numbers (`NaN`, `±Inf`, `10**400`), `str` exceeding `32,767` UTF-16 code units, unsupported container/key/value types, and duplicate resolved coordinates (`'T["r", "c"]'` + `'T[r, c]'`) raise `SpecificationError`.
  - Malformed or missing coordinates raise `InspectionError`. Type-changing or `None` overrides re-run incremental Stage A/B validation and raise `F8Error` on static type, runtime `Empty`, or evaluated string-length (`> 32,767` UTF-16) violations.

## 4. `TableAuditor` API and Exports

```python
auditor = compiled.table("Operations")
```

- Metadata properties: `id: str`, `title: str`, `subtitles: list[str]`, `sheet: str`, `rows: list[str]` (data rows only), `columns: list[str]` (non-gutter), `measure_columns: list[str]`, `shape: tuple[int, int]`, `len(auditor) -> int`.
- Lookups (`KeyError` if absent):
  - `auditor[row, col] -> CellScalarValue`: Alias for `value(row, col)` (non-2-tuple or non-`str` raises `TypeError`).
  - `value(row, col) -> CellScalarValue` / `num(row, col) -> float` (`TypeError` if non-numeric).
  - `formatted(row, col, *, unit: str = "") -> str`: Formatted display string with optional `unit`.
  - `row_values(row, cols: Sequence[str] | None = None) -> list[CellScalarValue]` / `row_nums(row, cols: Sequence[str] | None = None) -> list[float]`: Defaults to `measure_columns` (`TypeError` on bare `str`/`bytes`/`bytearray`/`memoryview`, non-`Sequence` containers, or non-`str` `cols` items).
  - `formula(row, col) -> str | None` (lowered Excel) / `expr(row, col) -> str | None` (`f8` source) / `address(row, col) -> str` (sheet-local A1) / `cell(row, col) -> TableCellInfo`.

### Table Markdown (`auditor.to_markdown`)

```python
md: MarkdownTable = auditor.to_markdown(
    view: TableViewMode = "values",
    *,
    rows: Sequence[str] | None = None,
    cols: Sequence[str] | None = None,
    include_section_headers: bool | None = None,
    show_ids: bool = False,
    compact: bool = False,
)
```

- `view` (`TableViewMode`; invalid raises `ValueError`): `"values"` (`"—"` for empty), `"formulas"` (lowered Excel or literal), `"expr"` (`f8` source or literal), `"addresses"` (A1). Only the first rendered `descriptor` column applies row indentation, empty-cell `row_id` fallback, and `[row_id]` suffixing; secondary `descriptor` columns render trimmed values or blank.
- Subsetting & formatting:
  - `rows`/`cols` reject bare `str`/`bytes`/`bytearray`/`memoryview`, non-`Sequence` containers, and non-`str` items with `TypeError` before key lookup (`KeyError` on unknown IDs); `cols` auto-prepends unlisted `descriptor` columns in declaration order.
  - `include_section_headers` defaults to `True` when `rows=None` and `False` when `rows` is passed (`True` with `rows` preserves caller `rows` order and duplicates, emitting each row's owning section header on section transitions while omitting unmatched headers).
  - `show_ids=True` appends `[id]` when normalized display text differs case-insensitively; `compact=True` disables column padding. Summary rows (`bold`/`subtotal`/`total`) are bolded; `TableAuditor` and `MarkdownTable` (`str` subclass) implement `_repr_markdown_()`.

### Dictionary Export (`auditor.to_dict`)

`auditor.to_dict(orient: TableOrient = "records")` (data rows x data cols, excluding section headers/gutters; invalid `orient` raises `ValueError`):

| `orient`              | Return type                             | Structure                                         |
| :-------------------- | :-------------------------------------- | :------------------------------------------------ |
| `"records"` (default) | `list[dict[str, CellScalarValue]]`      | `[{col_id: scalar}, ...]` (`pd.DataFrame` ready)  |
| `"dict"`              | `dict[str, list[CellScalarValue]]`      | `{col_id: [row_values]}`                          |
| `"index"`             | `dict[str, dict[str, CellScalarValue]]` | `{row_id: {col_id: scalar}}`                      |
| `"split"`             | `SplitDict`                             | `{"columns": [...], "index": [...], "data": ...}` |

## 5. `EmissionOptions`

Optional dict passed to `save` / `emit_workbook`:

- `values_only: bool = False`: Writes evaluated literals instead of live formulas; frozen runtime Excel errors emit as literal text strings `t="s"` (such as `"#DIV/0!"`) because `rust_xlsxwriter` lacks a static error-cell API.
- `omit_formula_cache: bool = False`: Skips populating Pass 4 results, emitting `rust_xlsxwriter`'s default `<v>0</v>` placeholder so Excel recalculates on open. When `False`, evaluated results populate `<v>` except ambiguous string formula outputs (`""`, `"42"`, `"TRUE"`, `"#N/A"`), which emit `t="str"` with an empty `<v></v>` cache.
- `strict: bool = False`: Raises `EmissionError` before workbook assembly if `has_errors()` is `True`.
- `title: str` / `author: str`: Workbook metadata (`author` defaults to `"f8 Compiler"`).

## 6. Inspection & Diagnostic Schemas (`f8.types`)

All inspection, diagnostic, and recompute `TypedDict`s, unions, protocols (`ModelView`), and aliases (`CellOverrides`, `CheckReportDict`, `Diagnostic`, `ModelSummary`, `CellInspection`, `DependencyTree`, `TableInspection`, `SheetInspection`, etc.) are exported from `f8` and `f8.types`; `CompiledModel`, `RecomputedModel`, and factory-only frozen value-equality `CheckReport` (returned by `.check()`) are exported from `f8`. Non-obvious quirks:

- `CellValueDict` tagged union: Raw inspection dicts (`inspect_cell`, `inspect_table`, `inspect_sheet`, `precedents_of`, `dependents_of`) return Rust-tagged payloads (`{"Number": 10.0}`, `{"Text": "s"}`, `{"Boolean": True}`, `"Empty"`, `{"Error": ExcelErrorVariant}` where `ExcelErrorVariant` is `"Div0" | "Value" | "Ref" | "Num" | "Na" | "Name"`). Call `f8.unbox_cell_value(val)` to convert to `CellScalarValue` (`compiled.value(...)` and `auditor.value(...)` unbox automatically).
- `TableSummary` counting: `row_count` includes section headers and row gutters, and `col_count` includes column gutters, whereas `cell_count` equals `formula_cells + empty_cells + descriptor_cells + measure_inputs` (`data_rows * data_cols`, classified in that precedence order). `ModelSummary.diagnostics_by_code` is sparse (non-zero codes only).
- `SheetCellKind` `"overflow"` vs. `"empty"`: In `inspect_sheet`, `"overflow"` marks spanned `grid`-mode descriptor runway cells (`is_descriptor=True`, `value="Empty"`, owning `table_id`/`row_id`/`col_id`), while `"empty"` marks unowned sheet canvas.
- Keys & notes: `TableInspection.cells` is keyed by `'Table["row", "col"]'`; `TableCellInfo.physical_a1` omits the sheet prefix (`"C14"`) whereas `CellInspection.physical_address` includes it (`"'Sheet'!C14"`). `TableCellInfo.note` and `RowInspection.note` expose cell and section-header notes.
- Dependency truncation: `DependencyNode.truncation` (`"none" | "already_expanded" | "max_depth"`) marks why a node's children were not expanded (`already_expanded` takes precedence over `max_depth`); `transitive_count` always reflects full-DAG reachability; `max_depth < 1` (or non-`int`/`bool`) or `recursive=False, max_depth > 1` raises `SpecificationError`.
