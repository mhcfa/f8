# Auditing and Diagnostics Reference

Model inspection and incremental recompute via `CompiledModel`, `RecomputedModel`, and `TableAuditor`, Markdown/dict exports, `f8.types` pointers and quirks, and the structured `F8Error` hierarchy.

## 1. `CompiledModel` API

```python
compiled = model.compile()
```

- `check(*, input_tables: Sequence[str] | None = None) -> CheckReport`: Bounded health-check triage grouping findings by `(code, severity)` with at most 5 targets per item (diversified round-robin across distinct affected tables for cell-level rules; `truncated_count` for overflow) and structured `next_action` pointers (`report.to_markdown()`, `report.to_dict()`, `_repr_markdown_()`).
- `diagnostics(*, codes: Sequence[DiagnosticCode] | None = None, severity: DiagnosticSeverity | None = None, sheets: Sequence[str] | None = None, tables: Sequence[str] | None = None, roots_only: bool = False, input_tables: Sequence[str] | None = None) -> list[Diagnostic]`: Filtered diagnostic list sorted errors-first, roots-first, then canonical workbook position (`roots_only=True` omits only propagated `RUNTIME_ERROR` cascades; non-runtime warnings remain unless filtered by `codes`/`severity`; `InspectionError` on unknown sheet/table; `SpecificationError` on invalid enum/option).
- `has_errors() -> bool`: Fast-path check returning `True` iff any `severity == "error"` diagnostic exists (unpropagated explicit `NA()` warnings return `False`).
- `unreferenced_inputs(*, sheets: Sequence[str] | None = None, tables: Sequence[str] | None = None) -> list[CellCoordinate]`: Lists non-null `measure` literal cells with zero downstream dependents (same union allowlist rules as `to_markdown`).
- `summary() -> ModelSummary`: Model-, sheet-, and table-level disjoint cell counts (`measure_inputs`, `formula_cells`, `descriptor_cells`, `empty_cells`) plus diagnostic rollups (`error_count`, `root_error_count`, `warning_count`, `diagnostics_by_code`).
- `errors() -> list[CellError]`: Runtime Excel error list sorted roots-first (`origin`, `root_causes`) with canonical position tie-breaking. Includes unpropagated explicit `NA()` warning cells; use `has_errors()` or `EmissionOptions(strict=True)` to gate hard failures.
- `to_markdown(detail: ModelMarkdownDetail = "values", *, sheets: Sequence[str] | None = None, tables: Sequence[str] | None = None, show_ids: bool = True) -> str`: Whole-workbook GFM overview (see below).
- `table(table: str) -> TableAuditor`: High-level 2D table wrapper for lookups and exports.
- `value(target: str, row: str | None = None, col: str | None = None) -> CellScalarValue`: Unboxed scalar (`float | str | bool | None`, or Excel error string `"#DIV/0!"`, etc.).
- `num(target: str, row: str | None = None, col: str | None = None) -> float`: Numeric `float` (`TypeError` if text, `bool`, `None`, or error).
- `formatted(target: str, row: str | None = None, col: str | None = None, *, unit: str = "") -> str`: Formatted display string. Optional `unit` suffixes finite non-date numbers inside negative accounting parens, such as `"($115.0M)"`.
- `inspect_cell(target: str, row: str | None = None, col: str | None = None) -> CellInspection`: Full cell record (values, formulas, formatting, direct precedents/dependents).
- `inspect_table(table: str) -> TableInspection`: Raw 2D table inspection dict (includes `TableCellInfo.note` and section-header `RowInspection.note`).
- `inspect_sheet(sheet: str) -> SheetInspection`: Physical worksheet grid, bounding box, and column widths.
- `precedents_of(target: str, row: str | None = None, col: str | None = None, recursive: bool | None = None, *, max_depth: int | None = None, format: DependencyTraceFormat = "tree") -> DependencyTree`: Upstream precedent trace (`format="tree" | "flat"`, bounded via `max_depth`, full-DAG `transitive_count`, node `depth`, `formula_expr`, and `truncation`).
- `dependents_of(target: str, row: str | None = None, col: str | None = None, recursive: bool | None = None, *, max_depth: int | None = None, format: DependencyTraceFormat = "tree") -> DependencyTree`: Downstream dependent trace (same options and node fields as `precedents_of`).
- `recompute(overrides: CellOverrides) -> RecomputedModel`: Immutable, value-only incremental Pass 4 recompute pinning any existing literal or formula cell to a finite scalar literal (see below).
- `save(path: str | Path, options: EmissionOptions | None = None) -> None`: Writes `.xlsx` to `path` (creates parent dirs).
- `emit_workbook(options: EmissionOptions | None = None) -> bytes`: Emits `.xlsx` as in-memory `bytes`.

### Incremental Recompute (`RecomputedModel`)

```python
r1 = compiled.recompute({'WaccBuild["wacc", "val"]': 0.09})
r2 = r1.recompute({("Assumptions", "margin", "2026E"): 0.25})
```

- Methods: `recompute(overrides: CellOverrides) -> RecomputedModel`, `value(...) -> CellScalarValue`, `num(...) -> float`, `formatted(..., *, unit: str = "") -> str`, `errors() -> list[CellError]`, `check(*, input_tables=None) -> CheckReport`, `diagnostics(...) -> list[Diagnostic]`, and `has_errors() -> bool`. Both `CompiledModel` and `RecomputedModel` satisfy the shared `ModelView` protocol (`check`, `diagnostics`, `has_errors`, `errors`, `value`, `num`, `formatted`, `recompute`) for reusable read and scenario helpers.
- Pinning & chaining: Any literal or formula cell can be pinned without mutating the base `CompiledModel` or prior handles; downstream chains preserve earlier pins (`r2` keeps `r1`'s pins unless explicitly overridden again), short-circuiting no-op pins while still recording the pin barrier. Value-only: Pass 5 layout (`physical_address`, `grid` widths, print scale) and Pass 6a lowered formulas (`excel_formula`) remain frozen from the base compile; `.xlsx` emission and structural inspection stay on `CompiledModel`. For multi-scenario workbooks, compile each scenario freshly and run `check()` to catch scenario-dependent column-width or print-scale changes (`PRINT_LOW_SCALE`, `GRID_MEASURE_TEXT_INFLATION`).
- `CheckReport` drill-downs: `recomputed.check().to_markdown()` renders `to_markdown("layout")` and `unreferenced_inputs` next-action snippets for the base `CompiledModel`, while `diagnostics` runs on either view.
- Override validation (`CellOverrides`): Accepts `dict` or `collections.abc.Mapping` (sequences such as `list`/`tuple` raise `SpecificationError`) keyed by `CellCoordinateKey` (`str` coordinate or 3-tuple `(table, row, col)`). Values must be `float | int | str | bool | None` (`bool` binds as `Boolean`, never `Number`; `NaN`/`±Inf`/overflowing `int` such as `10**400`, `str` exceeding `32,767` UTF-16 code units, unsupported container/key/value types, and duplicate resolved coordinates such as `'T["r", "c"]'` + `'T[r, c]'` raise `SpecificationError`; malformed or missing coordinates raise `InspectionError`; type-changing or `None` overrides re-run incremental Stage A/B validation and raise `F8Error` on static type or runtime `Empty` violations).

### Coordinate Addressing

Cell methods (`value`, `num`, `formatted`, `inspect_cell`, `precedents_of`, `dependents_of`) accept either a 1-arg string (`'Table["row", "col"]'` with `\"`/`\\` escapes, shorthand `"Table['row', 'col']"`, or unquoted `'Table[row, col]'` for ASCII word IDs (`[A-Za-z0-9_]+`)) or 3 positional args `(table, row, col)` supporting arbitrary non-empty IDs. Missing entities or malformed strings raise `InspectionError`.

### Whole-Workbook Markdown (`compiled.to_markdown`)

- Header line reports disjoint cell counts plus diagnostic counts: `Cells: N (M inputs, F formulas, D descriptors, E empty) | Errors: X | Warnings: Y`.
- `detail` modes (`ModelMarkdownDetail`; invalid mode or non-`str` raises `SpecificationError`):
  - `"values"` (default): Compact unpadded GFM tables with formatted values, bold summary rows, `"—"` for empty measure cells, and scoped `## Runtime Errors` for `severity == "error"` failures sorted roots-first.
  - `"index"`: Coordinate catalog per table (`Columns:` with roles/headers; `Rows:` with section headers, IDs, descriptor labels, and `(subtotal)`/`(total)` tags), zero measure values (`show_ids` ignored), and scoped `## Runtime Errors`.
  - `"layout"`: 2D worksheet geometry map rendered from authored `Band` -> `Lane` -> `Table` placement (`show_ids` ignored) with `## Diagnostics` rendering scoped layout/print diagnostics and hard `severity == "error"` runtime errors (omitting non-layout warnings). Inline geometry flags: `!` on `fit_width` page fills `>0.95pg`, `[low scale <60%]` on heavily scaled prints, `sub:{n}({chars}ch>w)` subtitle width overflow, `title->{col} (+{n} empty)` title banner overhang, `req:{w}` demand on multi-col `grid` descriptors, `wrap:{n}` wrapped-cell counts, and `(context)` on unselected sibling tables under partial `tables` filtering.
- Filtering & annotations: `sheets`/`tables` form a strict union allowlist (`InspectionError` on unknown; invalid sequence/element type or bare `str`/`bytes`/`bytearray` raises `SpecificationError`; empty allowlist emits header only; empty sheet emits `_(no tables)_`). `show_ids=True` (`"values"` only; non-`bool` raises `SpecificationError`) appends `[id]` when display text differs case-insensitively and prepends a `Row` column on descriptor-less tables.

### Diagnostic Codes & `EmissionOptions`

`DiagnosticCode` values in canonical order (all non-`RUNTIME_ERROR` codes emit `"warning"`):

- Runtime:
  - `RUNTIME_ERROR`: Exact AST error-origin tracing; unpropagated explicit `NA()` emits `"warning"` and escalates to `"error"` if propagated downstream (`XLOOKUP`/`XMATCH` not-found `#N/A` is always `"error"`).
- Layout & print:
  - `PRINT_LOW_SCALE`: Estimated worksheet print scale below `60%`.
  - `PRINT_PAGE_OVERFLOW`: Divisible `fit_width` page group exceeding `0.95` pages, or a single-table `0.95..=1.25` page orphan tail.
  - `SUBTITLE_OVERFLOW`: Table subtitle wider than its lane or sheet runway.
  - `HEADER_CLIP`: Column `group` banner wider than its spanned columns.
  - `GRID_MEASURE_TEXT_INFLATION`: Measure text cell inflating uniform `grid` width above the non-text floor.
  - `AUTO_MIXED_COLUMN_ROLES`: On `auto` sheets, a `descriptor` column shares a physical column with a `measure` column and strictly widens it.
  - `STACKED_COLUMN_MISALIGNMENT`: Vertically stacked tables sharing `start_col` and `>= 2` identical `measure` column IDs with at least `50%` Jaccard overlap (`shared / union >= 0.5`) place them at different physical columns (`auto` and `grid`, compared against the highest-overlap earlier sibling).
- Formula & spec:
  - `SUBTOTAL_DOUBLE_COUNT`: `SUM` or additive chain double-counts a pure-linear subtotal and its positive component(s); excludes accounting addbacks (negative coefficients) and temporal roll-forwards or corkscrews.
  - `IFERROR_ZERO_IN_DISTRIBUTION`: Zero-on-error fallback (`IFERROR(..., 0)`, `IF(ISERROR(...), 0, ...)`, `IF(NOT(ISERROR(...)), ..., 0)`, plus `ROUND*`/`-` wrappers and single-ref aliases) feeds `AVERAGE`, `MEDIAN`, `STDEV.S`, `PERCENTILE.INC` arg 0, or slice / `>= 3`-arg `MIN` (excludes 2-arg `MIN` clamps).
  - `DEAD_VECTOR_EXPR`: A 100%-overridden `row.expr` or `col.expr`, a `row.expr` on a 0-measure table, or a `descriptor`-column `col.expr` discarded in Pass 2.
  - `FORMULA_COMPLEXITY`: Formula exceeds `20` syntactic AST references or `500` lowered UTF-16 code units (including leading `=`).
  - `VECTOR_LITERAL_OVERRIDE`: Non-null 0D literal strictly between inherited vector-rule cells on an active `row.expr` or `col.expr` axis (boundary 0D formula overrides do not bracket adjacent literals).
  - `FORMULA_HARDCODED_LITERAL`: Formula contains a numeric literal outside `{0, 1, 2, -1, -2}` (and `-0.0`) that is not a direct signed numeric literal at an exempt discrete API slot (`ROUND`/`ROUNDUP`/`ROUNDDOWN` `num_digits`, `PMT`/`PV`/`FV`/`NPER`/`RATE` `type`, `IRR`/`XIRR`/`RATE` `guess`, `YEARFRAC` `basis`, `XLOOKUP`/`XMATCH` `match_mode`/`search_mode`, `INDEX` `row_num`/`col_num`, `DATE` `year`/`month`/`day`, `PERCENTILE.INC` `k`); compound expressions inside exempt slots are still scanned (non-blocking warning, omitted from `to_markdown("layout")`).
- Value & format:
  - `BASIS_POINTS_ROUNDED_ZERO`: Finite numeric cell formatted as `"basis_points"` has `|v| > 1e-9` yet rounds to zero at its resolved `decimals` (rendering `"0 bps"` / `"0.0 bps"`), evaluated against active values on both `CompiledModel` and `RecomputedModel`.
- Opt-in:
  - `UNREFERENCED_INPUT`: Non-null `measure` literal with zero downstream dependents; emitted only when `input_tables` is provided.

- `EmissionOptions`: Optional dict passed to `save` / `emit_workbook`: `values_only: bool = False` (literals instead of live formulas; frozen runtime Excel errors emit as literal text strings `t="s"` such as `"#DIV/0!"` because `rust_xlsxwriter` lacks a static error-cell API), `omit_formula_cache: bool = False` (skip populating Pass 4 results, emitting `rust_xlsxwriter`'s default `<v>0</v>` placeholder so Excel recalculates on open; when `False`, evaluated results populate `<v>` except ambiguous string formula outputs such as `""`, `"42"`, `"TRUE"`, or `"#N/A"`, which emit `t="str"` with an empty `<v></v>` cache), `strict: bool = False` (raise `EmissionError` before workbook assembly if `has_errors()` is `True`), `title: str`, `author: str` (default `"f8 Compiler"`).

## 2. `TableAuditor` API and Exports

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

- `view` (`TableViewMode`; invalid raises `ValueError`; only the first rendered `descriptor` column applies row indentation, empty-cell `row_id` fallback, and `[row_id]` suffixing, while secondary `descriptor` columns render trimmed values or blank): `"values"` (`"—"` for empty), `"formulas"` (lowered Excel or literal), `"expr"` (`f8` source or literal), `"addresses"` (A1).
- Subsetting & formatting: `rows`/`cols` reject bare `str`/`bytes`/`bytearray`/`memoryview`, non-`Sequence` containers, and non-`str` items with `TypeError` before key lookup (`KeyError` on unknown IDs); `cols` auto-prepends unlisted `descriptor` columns in declaration order. `include_section_headers` defaults to `True` when `rows=None` and `False` when `rows` is passed (`True` with `rows` preserves caller `rows` order and duplicates, emitting each row's owning section header on section transitions while omitting unmatched headers). `show_ids=True` appends `[id]` when normalized display text differs case-insensitively; `compact=True` disables column padding. Summary rows (`bold`/`subtotal`/`total`) are bolded; `TableAuditor` and `MarkdownTable` (`str` subclass) implement `_repr_markdown_()`.

### Dictionary Export (`auditor.to_dict`)

`auditor.to_dict(orient: TableOrient = "records")` (data rows x data cols, excluding section headers/gutters):

| `orient`              | Return type                             | Structure                                         |
| :-------------------- | :-------------------------------------- | :------------------------------------------------ |
| `"records"` (default) | `list[dict[str, CellScalarValue]]`      | `[{col_id: scalar}, ...]` (`pd.DataFrame` ready)  |
| `"dict"`              | `dict[str, list[CellScalarValue]]`      | `{col_id: [row_values]}`                          |
| `"index"`             | `dict[str, dict[str, CellScalarValue]]` | `{row_id: {col_id: scalar}}`                      |
| `"split"`             | `SplitDict`                             | `{"columns": [...], "index": [...], "data": ...}` |

## 3. Inspection & Diagnostic Schemas (`f8.types`)

All inspection and diagnostic `TypedDict`s, unions, protocols, and recompute type aliases (`ModelView`, `CellCoordinateKey`, `CellOverrides`, `CheckReportDict`, `CheckItem`, `CheckStatus`, `Diagnostic`, `DiagnosticCode`, `DiagnosticSeverity`, `RuntimeErrorOrigin`, `NextAction`, `DiagnosticsNextAction`, `LayoutNextAction`, `UnreferencedInputsNextAction`, `ModelSummary`, `SheetSummary`, `TableSummary`, `CellError`, `CellInspection`, `CellNeighborInspection`, `DependencyTree`, `DependencyNode`, `DependencyTruncation`, `DependencyTraceFormat`, `TableInspection`, `FormatDefaults`, `ColumnInspection`, `RowInspection`, `TableCellInfo`, `SheetInspection`, `SheetRowInspection`, `SheetCellInspection`, `SplitDict`, `CellCoordinate`, `CellValueDict`, `NumberCellValueDict`, `TextCellValueDict`, `BooleanCellValueDict`, `ErrorCellValueDict`, `ExcelErrorCode`, `ExcelErrorVariant`, `SheetCellKind`) are exported from `f8` and `f8.types` (`CompiledModel`, `RecomputedModel`, and factory-only frozen value-equality `CheckReport` returned by `.check()` are exported from `f8`). Non-obvious quirks:

- `CellValueDict` tagged union: Raw inspection dicts (`inspect_cell`, `inspect_table`, `inspect_sheet`, `precedents_of`, `dependents_of`) return Rust-tagged payloads (`{"Number": 10.0}`, `{"Text": "s"}`, `{"Boolean": True}`, `"Empty"`, `{"Error": ExcelErrorVariant}` where `ExcelErrorVariant` is `"Div0" | "Value" | "Ref" | "Num" | "Na" | "Name"`). Call `f8.unbox_cell_value(val)` to convert to `CellScalarValue` (`compiled.value(...)` and `auditor.value(...)` unbox automatically).
- `TableSummary` counting: `row_count` includes section headers and row gutters, and `col_count` includes column gutters, whereas `cell_count` equals `formula_cells + empty_cells + descriptor_cells + measure_inputs` (`data_rows * data_cols`, classified in that precedence order). `ModelSummary.diagnostics_by_code` is sparse (non-zero codes only).
- `SheetCellKind` `"overflow"` vs. `"empty"`: In `inspect_sheet`, `"overflow"` marks spanned `grid`-mode descriptor runway cells (`is_descriptor=True`, `value="Empty"`, owning `table_id`/`row_id`/`col_id`), while `"empty"` marks unowned sheet canvas.
- Keys, notes & dependency truncation: `TableInspection.cells` is keyed by `'Table["row", "col"]'`; `TableCellInfo.physical_a1` omits the sheet prefix (`"C14"`) whereas `CellInspection.physical_address` includes it (`"'Sheet'!C14"`). `TableCellInfo.note` and `RowInspection.note` expose cell and section-header notes. `DependencyNode.truncation` (`"none" | "already_expanded" | "max_depth"`) replaces boolean pruning (`already_expanded` takes precedence over `max_depth`; `transitive_count` always reflects full-DAG reachability; `max_depth=0` or `recursive=False, max_depth>1` raises `SpecificationError`).

## 4. Structured Exception Hierarchy (`F8Error`)

All compiler, evaluation, inspection, and emission errors inherit from `F8Error(Exception)` with typed attributes:

- `F8Error` (`message: str`): Base class; raised directly on formula validation, evaluation, and lowering errors (unknown function, arity/`_` omission, duplicate direct aggregation cell references, Excel formula nesting/string-literal/arg-count/lowered-length limits, kind/shape/role/type/branch-unification mismatch, disallowed empty).
- `CycleDetectedError` (`cycle: list[str]`, `message: str`): Circular DAG dependency; `cycle` holds ordered coordinate loop (`['T["a", "c1"]', ...]`).
- `ReferenceResolutionError` (`coordinate: str`, `target_table: str`, `row: str | None`, `col: str | None`, `message: str`): Unresolved table/row/col key, active axis mismatch, inverted/discontinuous slice, or out-of-bounds `prev`/`next` offset.
- `FormulaParseError` (`table: str`, `row: str | None`, `col: str | None`, `token_offset: int | None`, `message: str`): Lexical or syntax error (`token_offset` is byte offset, or `None` on EOF).
- `SpecificationError` (`table: str | None`, `reason: str`, `message: str`): Schema, 3-tier lattice, formatting, theme, spatial layout, invalid diagnostic/trace/`to_markdown` query option, or `recompute` override container/type/duplicate/non-finite violation (`table=None` for manifest/theme/option/deserialization errors).
- `InspectionError` (`entity: str`, `message: str`): Unknown sheet/table/cell or malformed coordinate in `CompiledModel` / `RecomputedModel` inspection, diagnostics, or `recompute` overrides.
- `EmissionError` (`message: str`): OpenXML serialization failure, `strict=True` runtime error rejection, or file I/O failure in `save` / `emit_workbook`.
