# Auditing and Diagnostics Reference

Model inspection, diagnostics, `EmissionOptions`, and incremental recompute via `CompiledModel`, `RecomputedModel`, `CheckReport`, and `TableAuditor`, Markdown/object exports, `f8-engine` type quirks, and the structured `F8Error` hierarchy.

## 1. `CompiledModel` API

```ts
const compiled = model.compile()
```

- `check(options?: CheckOptions): CheckReport`: Bounded health-check triage (`{ inputTables?: readonly string[] }`) grouping findings by `(code, severity)` with at most 5 targets per item (round-robin across distinct affected tables for cell-level rules).
  - `CheckReport` properties: `status` (`"clean" | "warnings" | "errors"`), `errorCount`, `rootErrorCount`, `warningCount`, `items` (each `CheckItem` includes `rootCount`, `truncatedCount`, and `nextAction`).
  - Rendering & serialization: `report.toMarkdown()`, `report.toJSON()`.
- `diagnostics(filter?: DiagnosticFilter): Diagnostic[]`: Filtered diagnostic list (`{ codes?, severity?, sheets?, tables?, rootsOnly?, inputTables? }`) sorted errors-first, roots-first, then canonical workbook position (`rootsOnly: true` omits only propagated `RUNTIME_ERROR` cascades; `InspectionError` on unknown sheet/table; `SpecificationError` on invalid enum/option).
- `hasErrors(): boolean`: Fast-path check returning `true` iff any `severity === "error"` diagnostic exists (unpropagated explicit `NA()` warnings return `false`).
- `unreferencedInputs(options?: UnreferencedInputsOptions): CellCoordinate[]`: Lists non-null `measure` literal cells with zero downstream dependents (`{ sheets?, tables? }`, same union allowlist rules as `toMarkdown`).
- `summary(): ModelSummary`: Hierarchical counts and base diagnostic rollups (excluding opt-in `UNREFERENCED_INPUT`):
  - `ModelSummary`: `totalMeasureInputs`, `totalFormulaCells`, `totalDescriptorCells`, `totalEmptyCells`, `errorCount`, `rootErrorCount`, `warningCount`, `diagnosticsByCode`.
  - `SheetSummary`: `name`, `tables`, `totalCells` (no per-sheet disjoint breakdown).
  - `TableSummary`: `measureInputs`, `formulaCells`, `descriptorCells`, `emptyCells`.
- `errors(): CellError[]`: Runtime Excel error list sorted roots-first (`origin`, `rootCauses`) with canonical position tie-breaking. Includes unpropagated explicit `NA()` warning cells; use `hasErrors()` or `emitWorkbook({ strict: true })` to gate hard failures.
- `toMarkdown(options?: ModelMarkdownOptions): string` / `toMarkdown(detail: ModelMarkdownDetail, options?: Omit<ModelMarkdownOptions, "detail">): string`: Whole-workbook GFM overview (see below).
- `table(table: string): TableAuditor`: High-level 2D table wrapper for lookups and exports.
- `value(coord) / value(table, row, col): CellScalarValue`: Unboxed scalar (`number | string | boolean | null`, or Excel error string `"#DIV/0!"`, etc.).
- `num(coord) / num(table, row, col): number`: Numeric `number` (`TypeError` if text, `boolean`, `null`, or error).
- `formatted(coord, opts?) / formatted(table, row, col, opts?): string`: Formatted display string. Optional `opts?.unit` suffixes finite non-date numbers inside negative accounting parens, such as `"($115.0M)"`.
- `inspectCell(coord) / inspectCell(table, row, col): CellInspection`: Full cell record (values, formulas, formatting, direct precedents/dependents).
- `inspectTable(table: string): TableInspection`: Raw 2D table inspection object (includes `TableCellInfo.note` and section-header `RowInspection.note`).
- `inspectSheet(sheet: string): SheetInspection`: Physical worksheet grid, bounding box, and column widths.
- `precedentsOf(coord, opts?) / precedentsOf(table, row, col, opts?): DependencyTree`: Upstream precedent trace (`DependencyTraceOptions`: `{ recursive?, maxDepth?, format?: "tree" | "flat" }`, full-DAG `transitiveCount`, node `depth`, `formulaExpr`, `truncation`).
  - Traversal depth: Omitting both `recursive` and `maxDepth` defaults to depth `1` (direct neighbors); passing `maxDepth` alone traverses transitively up to that hop limit without requiring `recursive: true`; passing `recursive: true` without `maxDepth` traverses unbounded.
- `dependentsOf(coord, opts?) / dependentsOf(table, row, col, opts?): DependencyTree`: Downstream dependent trace (same options, depth rules, and node fields as `precedentsOf`).
- `recompute(overrides: CellOverrides): RecomputedModel`: Immutable, value-only incremental Pass 4 recompute pinning any existing literal or formula cell to a finite scalar literal (see below).
- `save(path: string, options?: EmissionOptions): void`: Writes `.xlsx` via `node:fs` (creates parent dirs).
- `emitWorkbook(options?: EmissionOptions): Uint8Array`: Emits `.xlsx` as in-memory `Uint8Array`.
- `dispose(): void` / `[Symbol.dispose](): void`: Idempotently frees WASM linear memory (subsequent calls throw `F8Error`; derived `RecomputedModel` handles remain valid until individually disposed).

### Incremental Recompute (`RecomputedModel`)

```ts
using r1 = compiled.recompute({ 'WaccBuild["wacc", "val"]': 0.09 })
using r2 = r1.recompute({ 'Assumptions["margin", "2026E"]': 0.25 })
```

- Shared `ModelView` interface: Both `CompiledModel` and `RecomputedModel` expose `recompute`, `value`, `num`, `formatted`, `errors`, `check`, `diagnostics`, and `hasErrors` for reusable read and scenario helpers; `RecomputedModel` also implements `dispose()` / `[Symbol.dispose]()` (post-dispose calls throw `F8Error`).
- Pinning, chaining & lifecycle:
  - Any literal or formula cell can be pinned without mutating the base `CompiledModel` or prior handles; downstream chains preserve earlier pins unless overridden again, short-circuiting no-op pins while still recording the pin barrier. Derived `RecomputedModel` handles remain valid after `compiled.dispose()` (shared `Arc<CompiledModel>`).
  - Value-only: Pass 5 layout (`physicalAddress`, `grid` widths, print scale) and Pass 6a lowered formulas (`excelFormula`) stay frozen from the base compile; `.xlsx` emission and structural inspection stay on `CompiledModel`. For multi-scenario workbooks, compile each scenario freshly and run `check()` to catch layout or scale changes (`PRINT_LOW_SCALE`, `GRID_MEASURE_TEXT_INFLATION`).
- `CheckReport` drill-downs: `recomputed.check().toMarkdown()` renders `toMarkdown("layout")` and `unreferencedInputs` next-action snippets for the base `CompiledModel`, while `diagnostics` runs on either view.
- Override validation (`CellOverrides = Readonly<Record<string, CellValueLiteral>>`):
  - `overrides` must be a plain object (`Object.prototype` or `null` prototype) whose own enumerable values are finite `number | string | boolean | null`.
  - `undefined`, `NaN`/`±Infinity`, strings exceeding `32,767` UTF-16 code units, arrays, functions, symbols, `bigint`, boxed primitives, non-plain/`toJSON` objects, and duplicate resolved coordinates (`'T["r", "c"]'` + `'T[r, c]'`) throw `SpecificationError`.
  - Malformed or missing coordinates throw `InspectionError`. Type-changing or `null` overrides re-run incremental Stage A/B validation and throw `F8Error` on static type, runtime `Empty`, or evaluated string-length (`> 32,767` UTF-16) violations.

### Coordinate Addressing

Cell methods (`value`, `num`, `formatted`, `inspectCell`, `precedentsOf`, `dependentsOf`) accept either a 1-arg string (`'Table["row", "col"]'` with `\"`/`\\` escapes, shorthand `"Table['row', 'col']"`, or unquoted `'Table[row, col]'` for ASCII word IDs `[A-Za-z0-9_]+`) or 3 positional args `(table, row, col)` supporting arbitrary non-empty IDs. Missing entities or malformed strings throw `InspectionError`.

### Whole-Workbook Markdown (`compiled.toMarkdown`)

`ModelMarkdownOptions`: `{ detail?: "values" | "index" | "layout", sheets?: readonly string[], tables?: readonly string[], showIds?: boolean }`.

- Header line reports sheet, table, and disjoint cell counts plus diagnostic counts: `Sheets: S | Tables: T | Cells: N (M inputs, F formulas, D descriptors, E empty) | Errors: X | Warnings: Y`.
- `detail` modes (`ModelMarkdownDetail`; invalid value throws `SpecificationError`):
  - `"values"` (default): Compact unpadded GFM tables with formatted values, bold summary rows, `"—"` for empty measure cells, and scoped `## Runtime Errors` for `severity === "error"` failures sorted roots-first.
  - `"index"`: Coordinate catalog per table (`Columns:` with roles/headers; `Rows:` with section headers, IDs, descriptor labels, and `(subtotal)`/`(total)` tags), zero measure values (`showIds` ignored), and scoped `## Runtime Errors`.
  - `"layout"`: 2D worksheet geometry map rendered from authored `BandInput` -> `LaneInput` -> `Table` placement (`showIds` ignored) with `## Diagnostics` rendering scoped layout/print diagnostics and hard `severity === "error"` runtime errors (omitting non-layout warnings).
    - Inline geometry flags: `!` on `fit_width` page fills `>0.95pg`, `[low scale <60%]` on heavily scaled prints, `sub:{n}({chars}ch>w)` subtitle width overflow, `title->{col} (+{n} empty)` title banner overhang, `req:{w}` demand on multi-col `grid` descriptors, `wrap:{n}` wrapped-cell counts, and `(context)` on unselected sibling tables under partial `tables` filtering.
- Filtering & annotations: `sheets`/`tables` form a strict union allowlist (`InspectionError` on unknown; invalid `sheets`/`tables` array/element types throw `SpecificationError`; empty allowlist emits header only; empty sheet emits `_(no tables)_`). `showIds: true` (default, `"values"` only; non-boolean throws `SpecificationError`) appends `[id]` when display text differs case-insensitively and prepends a `Row` column on descriptor-less tables.

### Diagnostic Codes

`DiagnosticCode` values in canonical order (all non-`RUNTIME_ERROR` codes emit `"warning"`):

- Runtime:
  - `RUNTIME_ERROR`: Exact AST error-origin tracing; unpropagated explicit `NA()` emits `"warning"` and escalates to `"error"` if propagated downstream (`XLOOKUP`/`XMATCH` not-found `#N/A` is always `"error"`).
- Layout & print:
  - `PRINT_LOW_SCALE`: Estimated worksheet print scale below `60%`.
  - `PRINT_PAGE_OVERFLOW`: Divisible `fit_width` page group exceeding `0.95` pages, or a single-table `(0.95, 1.25]` page orphan tail (`> 0.95` up to `1.25` pages).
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
  - `FORMULA_HARDCODED_LITERAL`: Formula contains a numeric literal outside `{0, 1, 2, -1, -2}` (and `-0.0`) outside an exempt discrete API slot (non-blocking warning, omitted from `toMarkdown("layout")`).
    - Exempt direct signed numeric literal slots: `ROUND`/`ROUNDUP`/`ROUNDDOWN` `num_digits`, `PMT`/`PV`/`FV`/`NPER`/`RATE` `type`, `IRR`/`XIRR`/`RATE` `guess`, `YEARFRAC` `basis`, `XLOOKUP`/`XMATCH` `match_mode`/`search_mode`, `INDEX` `row_num`/`col_num`, `DATE` `year`/`month`/`day`, and `PERCENTILE.INC` `k` (compound expressions inside exempt slots are still scanned).
- Value & format:
  - `BASIS_POINTS_ROUNDED_ZERO`: Finite numeric cell formatted as `"basis_points"` has `|v| > 1e-9` yet rounds to zero at its resolved `decimals` (rendering `"0 bps"` / `"0.0 bps"`), evaluated against active values on both `CompiledModel` and `RecomputedModel`.
- Opt-in:
  - `UNREFERENCED_INPUT`: Non-null `measure` literal with zero downstream dependents; emitted only when `inputTables` is provided.

### `EmissionOptions`

Optional object passed to `save` / `emitWorkbook`:

- `valuesOnly?: boolean` (default `false`): Writes evaluated literals instead of live formulas; frozen runtime Excel errors emit as literal text strings `t="s"` (such as `"#DIV/0!"`) because `rust_xlsxwriter` lacks a static error-cell API.
- `omitFormulaCache?: boolean` (default `false`): Skips populating Pass 4 results, emitting `rust_xlsxwriter`'s default `<v>0</v>` placeholder so Excel recalculates on open. When `false`, evaluated results populate `<v>` except ambiguous string formula outputs (`""`, `"42"`, `"TRUE"`, `"#N/A"`), which emit `t="str"` with an empty `<v></v>` cache.
- `strict?: boolean` (default `false`): Throws `EmissionError` before workbook assembly if `hasErrors()` is `true`.
- `title?: string` / `author?: string`: Workbook metadata (`author` defaults to `"f8 Compiler"`).

## 2. `TableAuditor` API and Exports

```ts
const auditor = compiled.table("Operations")
```

- Metadata properties: `id: string`, `title: string`, `subtitles: string[]`, `sheet: string`, `rows: string[]` (data rows only), `columns: string[]` (non-gutter), `measureColumns: string[]`, `shape: [number, number]`, `length: number`.
- Lookups (throws `InspectionError` if absent):
  - `value(row, col): CellScalarValue` / `num(row, col): number` (`TypeError` if non-numeric).
  - `formatted(row, col, opts?: FormattedOptions): string`: Formatted display string with optional `opts?.unit`.
  - `rowValues(row, cols?: readonly string[]): CellScalarValue[]` / `rowNums(row, cols?: readonly string[]): number[]`: Defaults to `measureColumns` (`SpecificationError` on non-array, sparse, or non-string `cols` before row lookup).
  - `formula(row, col): string | null` (lowered Excel) / `expr(row, col): string | null` (`f8` source) / `address(row, col): string` (sheet-local A1) / `cell(row, col): TableCellInfo`.

### Table Markdown (`auditor.toMarkdown`)

```ts
export interface TableMarkdownOptions {
  readonly view?: TableViewMode // "values" (default) | "formulas" | "expr" | "addresses"
  readonly rows?: readonly string[]
  readonly cols?: readonly string[]
  readonly includeSectionHeaders?: boolean
  readonly showIds?: boolean // default false
  readonly compact?: boolean // default false
}
const md = auditor.toMarkdown(options?: TableMarkdownOptions)
const mdView = auditor.toMarkdown(view: TableViewMode, options?: Omit<TableMarkdownOptions, "view">)
```

- `view` (`TableViewMode`; invalid throws `SpecificationError`): `"values"` (`"—"` for empty), `"formulas"` (lowered Excel or literal), `"expr"` (`f8` source or literal), `"addresses"` (A1). Only the first rendered `descriptor` column applies row indentation, empty-cell `rowId` fallback, and `[rowId]` suffixing; secondary `descriptor` columns render trimmed values or blank.
- Subsetting & formatting:
  - `rows`/`cols` reject non-array, sparse, and non-string inputs with `SpecificationError` (`InspectionError` on unknown row/col); `cols` auto-prepends unlisted `descriptor` columns in declaration order.
  - `includeSectionHeaders` defaults to `true` when `rows` is omitted and `false` when `rows` is passed (`true` with `rows` preserves caller `rows` order and duplicates, emitting each row's owning section header on section transitions while omitting unmatched headers).
  - `showIds: true` appends `[id]` when normalized display text differs case-insensitively; `compact: true` disables column padding. Summary rows (`bold`/`subtotal`/`total`) are bolded.

### Object Export (`auditor.toDict`)

`auditor.toDict(orient: TableOrient = "records")` (data rows x data cols, excluding section headers/gutters; invalid `orient` throws `SpecificationError`):

| `orient`              | Return type                                       | Structure                          |
| :-------------------- | :------------------------------------------------ | :--------------------------------- |
| `"records"` (default) | `Record<string, CellScalarValue>[]`               | `[{ [colId]: scalar }, ...]`       |
| `"dict"`              | `Record<string, CellScalarValue[]>`               | `{ [colId]: [rowValues] }`         |
| `"index"`             | `Record<string, Record<string, CellScalarValue>>` | `{ [rowId]: { [colId]: scalar } }` |
| `"split"`             | `SplitDict`                                       | `{ columns, index, data }`         |

## 3. Inspection & Diagnostic Types (`f8-engine`)

`CompiledModel`, `RecomputedModel`, factory-only `CheckReport` (returned by `.check()`), and all inspection, diagnostic, and recompute interfaces/unions (`ModelView`, `CellOverrides`, `CheckReportData`, `Diagnostic`, `ModelSummary`, `CellInspection`, `DependencyTree`, `TableInspection`, `SheetInspection`, etc.) are exported from `"f8-engine"`. Non-obvious quirks:

- `CellValueDict` tagged union: Raw inspection objects (`inspectCell`, `inspectTable`, `inspectSheet`, `precedentsOf`, `dependentsOf`) return Rust-tagged payloads (`{ Number: 10.0 }`, `{ Text: "s" }`, `{ Boolean: true }`, `"Empty"`, `{ Error: ExcelErrorVariant }` where `ExcelErrorVariant` is `"Div0" | "Value" | "Ref" | "Num" | "Na" | "Name"`). Call `unboxCellValue(val)` to convert to `CellScalarValue` (`compiled.value(...)` and `auditor.value(...)` unbox automatically).
- `TableSummary` counting: `rowCount` includes section headers and row gutters, and `colCount` includes column gutters, whereas `cellCount` equals `formulaCells + emptyCells + descriptorCells + measureInputs` (`dataRows * dataCols`, classified in that precedence order). `ModelSummary.diagnosticsByCode` is sparse (non-zero codes only).
- `SheetCellKind` `"overflow"` vs. `"empty"`: In `inspectSheet`, `"overflow"` marks spanned `grid`-mode descriptor runway cells (`isDescriptor: true`, `value: "Empty"`, owning `tableId`/`rowId`/`colId`), while `"empty"` marks unowned sheet canvas.
- Keys & notes: `TableInspection.cells` is keyed by `'Table["row", "col"]'`; `TableCellInfo.physicalA1` omits the sheet prefix (`"C14"`) whereas `CellInspection.physicalAddress` includes it (`"'Sheet'!C14"`). `TableCellInfo.note` and `RowInspection.note` expose cell and section-header notes.
- Dependency truncation: `DependencyNode.truncation` (`"none" | "already_expanded" | "max_depth"`) marks why a node's children were not expanded (`already_expanded` takes precedence over `max_depth`); `transitiveCount` always reflects full-DAG reachability; `maxDepth < 1` (or non-integer) or `{ recursive: false, maxDepth > 1 }` throws `SpecificationError`.

## 4. Structured Exception Hierarchy (`F8Error`)

All compiler, evaluation, inspection, and emission errors inherit from `F8Error extends Error` (exported from `"f8-engine"`) with typed properties:

- `F8Error` (`message: string`): Base class; thrown directly on formula validation, evaluation, post-Pass-4 conditional-format target type/null validation, evaluated formula text `> 32,767` UTF-16 (including during `recompute()`), and lowering errors (unknown function, arity/`_` omission, duplicate direct aggregation cell references, Excel formula nesting/string-literal/arg-count/lowered-length limits, kind/shape/role/type/branch-unification mismatch, disallowed empty), WASM sync init failure, or calls on a disposed `CompiledModel` / `RecomputedModel`.
- `CycleDetectedError` (`cycle: readonly string[]`, `message: string`): Circular DAG dependency; `cycle` holds ordered coordinate loop (`['T["a", "c1"]', ...]`).
- `ReferenceResolutionError` (`coordinate: string`, `targetTable: string`, `row: string | null`, `col: string | null`, `message: string`): Unresolved table/row/col key, active axis mismatch, inverted/discontinuous slice, or out-of-bounds `prev`/`next` offset.
- `FormulaParseError` (`table: string`, `row: string | null`, `col: string | null`, `tokenOffset: number | null`, `message: string`): Lexical or syntax error (`tokenOffset` is byte offset, or `null` on EOF).
- `SpecificationError` (`table: string | null`, `reason: string`, `message: string`): Schema, 3-tier lattice, formatting, theme, spatial layout, invalid diagnostic/trace/markdown/orient option, or `recompute` override container/type/duplicate/non-finite violation (`table: null` for manifest/theme/option/deserialization errors).
- `InspectionError` (`entity: string`, `message: string`): Unknown sheet/table/row/col/cell or malformed coordinate in `CompiledModel`, `RecomputedModel`, `TableAuditor`, diagnostics, or `recompute` overrides.
- `EmissionError` (`message: string`): OpenXML serialization failure, `strict: true` runtime error rejection, or file I/O failure in `save` / `emitWorkbook`.
