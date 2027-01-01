# Inspection, Recompute, and Emission Reference

## 1. `CompiledModel` Inspection API

Returned by `model.compile()` or `f8.compile(manifest, tables)` (full method signatures and `TypedDict`s in `f8.model`, `f8._core.pyi`, and `f8.types`). For `check()`, `diagnostics()`, `errors()`, `has_errors()`, `unreferenced_inputs()`, all 16 `DiagnosticCode`s, and `F8Error`, see `references/diagnostics-and-errors.md`.

- `summary()`: Returns hierarchical `ModelSummary` counts and base diagnostic rollups, excluding opt-in `UNREFERENCED_INPUT`; `SheetSummary` reports `total_cells` with no per-sheet disjoint breakdown.
- `to_markdown(...)` & `table(id)`: Export whole-workbook GFM overviews (Section 2) or open a `TableAuditor` wrapper (Section 4).
- `value(...)` & `num(...)`: Return an unboxed `CellScalarValue` (Excel errors as strings like `"#DIV/0!"`) or `float` (`num` raises `TypeError` on non-numeric values).
- `formatted(..., *, unit="")`: Returns the formatted display string; optional `unit` suffixes finite non-date numbers inside negative accounting parens, such as `"($115.0M)"`.
- `inspect_cell`, `inspect_table`, and `inspect_sheet`: Return raw cell, 2D table, or physical worksheet inspection dicts (see Section 6 for tagged-value and field quirks).
- `recompute(overrides)`: Runs an immutable, value-only incremental Pass 4 recompute (Section 3).
- `save(path, options=None)` & `emit_workbook(options=None)`: Write `.xlsx` to `path` (creating parent dirs) or return in-memory `bytes` (Section 5).

### Dependency Tracing (`precedents_of`, `dependents_of`)

- Return shape: Both return `DependencyTree` (`recursive`, `max_depth`, `format="tree" | "flat"`) with full-DAG `transitive_count`, node `depth`, `formula_expr`, and `truncation`.
- Default & bounded depth: Omitting `recursive` and `max_depth` defaults to depth `1` (direct neighbors); passing `max_depth` alone traverses transitively up to that hop limit.
- Unbounded traversal: Passing `recursive=True` without `max_depth` traverses the full reachable DAG.

### Coordinate Addressing

- 1-arg string coords: Cell methods accept `'Table["row", "col"]'` (with `\"` and `\\` escapes), `"Table['row', 'col']"`, or unquoted `'Table[row, col]'` for ASCII `[A-Za-z0-9_]+`.
- 3-arg coords: Pass `(table, row, col)` positionally to `value`, `num`, `formatted`, `inspect_cell`, `precedents_of`, or `dependents_of` for arbitrary non-empty IDs.
- Errors: Missing entities or malformed coordinate strings raise `InspectionError`.

## 2. Whole-Workbook Markdown (`compiled.to_markdown`)

Entrypoint: `compiled.to_markdown(detail="values", *, sheets=None, tables=None, show_ids=True)` (`f8.model`, `f8.types`).

- Header line: Reports `Sheets: S | Tables: T | Cells: N (M inputs, F formulas, D descriptors, E empty) | Errors: X | Warnings: Y`.
- `sheets` / `tables` allowlist: Strict union filter (`InspectionError` on unknown; invalid sequence, element type, or bare `str`, `bytes`, or `bytearray` raises `SpecificationError`).
- Empty filter outputs: An empty allowlist emits the header line only, and an empty sheet emits `_(no tables)_`.
- `show_ids` (`"values"` only): Defaults to `True` (non-`bool` raises `SpecificationError`; ignored elsewhere), appending `[id]` on case-insensitive mismatch and prepending `Row` on descriptor-less tables.

### `detail` Modes (`ModelMarkdownDetail`)

Invalid mode or non-`str` raises `SpecificationError`:

| Mode                 | Output                                                                                                                                                                        |
| :------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `"values"` (default) | Compact unpadded GFM tables, bold summary rows, `"—"` for empty measure cells, and scoped `## Runtime Errors` for `severity == "error"`, sorted roots-first                   |
| `"index"`            | Per-table `Columns:` (roles, headers) and `Rows:` (section headers, IDs, labels, summary tags), zero measure values, and scoped `## Runtime Errors` for `severity == "error"` |
| `"layout"`           | 2D `Band` -> `Lane` -> `Table` geometry map with `## Diagnostics` for layout, print, and hard runtime errors (omits non-layout warnings)                                      |

### Inline Geometry Flags (`detail="layout"`)

| Flag                        | Meaning                                                         |
| :-------------------------- | :-------------------------------------------------------------- |
| `!`                         | `fit_width` page fill exceeding `0.95pg`                        |
| `[low scale <60%]`          | Heavily scaled worksheet print output                           |
| `sub:{n}({chars}ch>w)`      | Subtitle width overflow                                         |
| `title->{col} (+{n} empty)` | Title banner overhang                                           |
| `req:{w}`                   | Width demand on multi-column `grid` descriptors                 |
| `wrap:{n}`                  | Wrapped-cell count                                              |
| `(context)`                 | Unselected sibling table shown under partial `tables` filtering |

## 3. Incremental Recompute (`RecomputedModel`)

```python
r1 = compiled.recompute({'WaccBuild["wacc", "val"]': 0.09})
r2 = r1.recompute({("Assumptions", "margin", "2026E"): 0.25})
```

### Pinning & Chaining

- Shared `ModelView` protocol: Both `CompiledModel` and `RecomputedModel` expose `recompute`, `value`, `num`, `formatted`, `errors`, `check`, `diagnostics`, and `has_errors`.
- Pin immutability: Any literal or formula cell can be pinned without mutating base or prior handles.
- Chained barriers: Downstream recomputes preserve earlier pins unless overridden, short-circuiting no-op pins while keeping the pin barrier.
- Value-only overlay: Pass 5 layout (`physical_address`, `grid` widths, print scale) and Pass 6a lowered formulas (`excel_formula`) stay frozen from the base compile.
- Base-only operations: `.xlsx` emission and structural inspection stay on `CompiledModel`.
- Multi-scenario workbooks: Compile each scenario freshly and run `check()` to catch layout or scale changes (`PRINT_LOW_SCALE`, `GRID_MEASURE_TEXT_INFLATION`).
- `CheckReport` drill-downs: `recomputed.check().to_markdown()` renders `to_markdown("layout")` and `unreferenced_inputs` snippets for the base `CompiledModel`, while `diagnostics` runs on either view.

### Override Validation (`CellOverrides`)

- Container & keys (`SpecificationError`): Accepts `dict` or `collections.abc.Mapping` (sequences fail) keyed by `CellCoordinateKey`, either a `str` coordinate or `(table, row, col)` 3-tuple.
- Accepted values: `float | int | str | bool | None`, where `bool` binds as `Boolean` rather than `Number`.
- Rejected override values (`SpecificationError`): `NaN`, `±Inf`, overflowing ints (`10**400`), `str > 32,767` UTF-16 code units, and unsupported container, key, or value types.
- Duplicate override keys (`SpecificationError`): Supplying two forms of the same coordinate (`'T["r", "c"]'` and `'T[r, c]'`) fails.
- Coordinate errors: Malformed or missing override coordinates raise `InspectionError`.
- Incremental typing (`F8Error`): Type-changing or `None` overrides re-run Stage A/B checks, failing on static type, runtime `Empty`, or evaluated string `> 32,767` UTF-16.

## 4. `TableAuditor` API and Exports

Opened via `compiled.table(id)` (full properties and method signatures in `f8.audit`; `rows` contains data rows only, `columns` omits gutters, `len(auditor)` returns data row count, and `TableAuditor` implements `_repr_markdown_()`).

### Lookups

- Entity errors: Unknown row or column IDs raise `KeyError`; `num(row, col)` raises `TypeError` on non-numeric cells.
- Indexing & value queries: `auditor[row, col]` aliases `value(row, col)` (non-2-tuple or non-`str` raises `TypeError`), alongside `num` and `formatted` with optional `unit`.
- Metadata queries: `formula` returns lowered Excel, `expr` returns `f8` source, `address` returns sheet-local A1, and `cell` returns `TableCellInfo`.
- Row slices: `row_values(row, cols=None)` and `row_nums(row, cols=None)` default to `measure_columns`, raising `TypeError` on bare `str`, `bytes`, `bytearray`, `memoryview`, non-`Sequence`, or non-`str` items.

### Table Markdown (`auditor.to_markdown`)

Entrypoint: `auditor.to_markdown(view="values", *, rows=None, cols=None, include_section_headers=None, show_ids=False, compact=False)` returning `MarkdownTable` (`str` subclass with `_repr_markdown_()`; full signature in `f8.audit`). Invalid `view` raises `ValueError`.

| `view`        | Cell rendering                    |
| :------------ | :-------------------------------- |
| `"values"`    | Formatted values (`"—"` empty)    |
| `"formulas"`  | Lowered Excel formula or literal  |
| `"expr"`      | `f8` source expression or literal |
| `"addresses"` | Sheet-local A1 coordinate         |

- Descriptor columns: Only the first rendered `descriptor` column applies row indentation, empty-cell `row_id` fallback, and `[row_id]` suffixing; secondary `descriptor` columns render trimmed values or blank.
- `rows` / `cols` types: Bare `str`, `bytes`, `bytearray`, `memoryview`, non-`Sequence` containers, or non-`str` items raise `TypeError` before lookup; unknown IDs raise `KeyError`.
- Descriptor auto-prepend: Passing `cols` automatically prepends unlisted `descriptor` columns in declaration order.
- `include_section_headers` default: `True` when `rows=None`, and `False` when `rows` is passed.
- Subset headers: Passing `include_section_headers=True` with `rows` preserves caller order and duplicates, emitting owning headers on transitions and omitting unmatched headers.
- Formatting flags: `show_ids=True` appends `[id]` when normalized display text differs case-insensitively, `compact=True` disables column padding, and `bold`, `subtotal`, and `total` rows render bold.

### Dictionary Export (`auditor.to_dict`)

`auditor.to_dict(orient: TableOrient = "records")` exports data rows x data cols excluding section headers and gutters (invalid `orient` raises `ValueError`):

| `orient`              | Return type                             | Structure                                         |
| :-------------------- | :-------------------------------------- | :------------------------------------------------ |
| `"records"` (default) | `list[dict[str, CellScalarValue]]`      | `[{col_id: scalar}, ...]` (`pd.DataFrame` ready)  |
| `"dict"`              | `dict[str, list[CellScalarValue]]`      | `{col_id: [row_values]}`                          |
| `"index"`             | `dict[str, dict[str, CellScalarValue]]` | `{row_id: {col_id: scalar}}`                      |
| `"split"`             | `SplitDict`                             | `{"columns": [...], "index": [...], "data": ...}` |

## 5. `EmissionOptions`

Optional dict passed to `save` or `emit_workbook`:

- `values_only: bool = False`: Writes evaluated literals instead of live formulas.
- Frozen error cells: Under `values_only=True`, runtime Excel errors emit as literal text `t="s"` (like `"#DIV/0!"`) because `rust_xlsxwriter` lacks a static error-cell API.
- `omit_formula_cache: bool = False`: Skips Pass 4 cache writes so `rust_xlsxwriter` emits `<v>0</v>` and Excel recalculates on open.
- Ambiguous cached strings: When `omit_formula_cache` is `False`, string formula outputs like `""`, `"42"`, `"TRUE"`, and `"#N/A"` emit `t="str"` with an empty `<v></v>` cache.
- `strict: bool = False`: Raises `EmissionError` before workbook assembly if `has_errors()` is `True`.
- `title: str` / `author: str`: Workbook metadata (`author` defaults to `"f8 Compiler"`).

## 6. Inspection & Diagnostic Schemas (`f8.types`)

All inspection, diagnostic, and recompute `TypedDict`s, unions, protocols (`ModelView`), and aliases are exported from `f8` and `f8.types`; `CompiledModel`, `RecomputedModel`, and factory-only frozen value-equality `CheckReport` (returned by `.check()`) are exported from `f8`. Non-obvious quirks:

- `CellValueDict` tagged union: Raw inspection dicts (`inspect_cell`, `inspect_table`, `inspect_sheet`, `precedents_of`, `dependents_of`) return `{"Number": ...}`, `{"Text": ...}`, `{"Boolean": ...}`, `"Empty"`, or `{"Error": ...}`.
- `ExcelErrorVariant`: Error payloads carry `"Div0" | "Value" | "Ref" | "Num" | "Na" | "Name"`.
- Unboxing: Call `f8.unbox_cell_value(val)` to convert raw payloads to `CellScalarValue` (`compiled.value(...)` and `auditor.value(...)` unbox automatically).
- `TableSummary` axes: `row_count` includes section headers and row gutters, and `col_count` includes column gutters.
- `TableSummary` cells: `cell_count` equals `formula_cells + empty_cells + descriptor_cells + measure_inputs` (`data_rows * data_cols`, classified in that precedence order).
- Sparse diagnostic rollups: `ModelSummary.diagnostics_by_code` includes only codes with non-zero counts.
- `SheetCellKind` `"overflow"` vs. `"empty"`: In `inspect_sheet`, `"overflow"` marks spanned `grid` descriptor runways (`is_descriptor=True`, `value="Empty"`, owning `table_id`, `row_id`, `col_id`); `"empty"` marks unowned canvas.
- Table keys & addresses: `TableInspection.cells` keys by `'Table["row", "col"]'`; `TableCellInfo.physical_a1` omits sheet prefix (`"C14"`), while `CellInspection.physical_address` includes it (`"'Sheet'!C14"`).
- Inspection notes: `TableCellInfo.note` and `RowInspection.note` expose cell and section-header notes.
- Dependency truncation: `DependencyNode.truncation` (`"none" | "already_expanded" | "max_depth"`) marks why children stopped expanding (`already_expanded` takes precedence over `max_depth`); `transitive_count` reflects full-DAG reachability.
- `max_depth` bounds (`SpecificationError`): `max_depth < 1` (or non-`int` / `bool`) or `recursive=False, max_depth > 1` raises `SpecificationError`.
