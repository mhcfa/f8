# Inspection, Recompute, and Emission Reference

## 1. `CompiledModel` Inspection API

Returned by `model.compile()` or `compile(manifest, tables)` (full method signatures and return types in `f8-engine` `.d.ts`). For `check()`, `diagnostics()`, `errors()`, `hasErrors()`, `unreferencedInputs()`, all 16 `DiagnosticCode`s, and `F8Error`, see `references/diagnostics-and-errors.md`.

- `summary()`: Returns hierarchical `ModelSummary` counts and base diagnostic rollups, excluding opt-in `UNREFERENCED_INPUT`; `SheetSummary` reports `totalCells` with no per-sheet disjoint breakdown.
- `toMarkdown(...)` & `table(id)`: Export whole-workbook GFM overviews (Section 2) or open a `TableAuditor` wrapper (Section 4).
- `value(...)` & `num(...)`: Return an unboxed `CellScalarValue` (Excel errors as strings like `"#DIV/0!"`) or `number` (`num` throws `TypeError` on non-numeric values).
- `formatted(..., opts?)`: Returns the formatted display string; optional `opts?.unit` suffixes finite non-date numbers inside negative accounting parens, such as `"($115.0M)"`.
- `inspectCell`, `inspectTable`, and `inspectSheet`: Return raw cell, 2D table, or physical worksheet inspection records (see Section 6 for tagged-value and field quirks).
- `recompute(overrides)`: Runs an immutable, value-only incremental Pass 4 recompute (Section 3).
- `save(path, options?)` & `emitWorkbook(options?)`: Write `.xlsx` via `node:fs` (creating parent dirs) or return an in-memory `Uint8Array` (Section 5).

### Dependency Tracing (`precedentsOf`, `dependentsOf`)

- Return shape: Both return `DependencyTree` (`DependencyTraceOptions`: `{ recursive?, maxDepth?, format?: "tree" | "flat" }`) with full-DAG `transitiveCount`, node `depth`, `formulaExpr`, and `truncation`.
- Default & bounded depth: Omitting `recursive` and `maxDepth` defaults to depth `1` (direct neighbors); passing `maxDepth` alone traverses transitively up to that hop limit.
- Unbounded traversal: Passing `recursive: true` without `maxDepth` traverses the full reachable DAG.

### Coordinate Addressing

- 1-arg string coords: Cell methods accept `'Table["row", "col"]'` (with `\"` and `\\` escapes), `"Table['row', 'col']"`, or unquoted `'Table[row, col]'` for ASCII `[A-Za-z0-9_]+`.
- 3-arg coords: Pass `(table, row, col)` positionally to `value`, `num`, `formatted`, `inspectCell`, `precedentsOf`, or `dependentsOf` for arbitrary non-empty IDs.
- Errors: Missing entities or malformed coordinate strings throw `InspectionError`.

### WASM Lifecycle

- `dispose()` / `[Symbol.dispose]()`: Idempotently frees WASM linear memory on `CompiledModel` and `RecomputedModel`; subsequent calls on a disposed handle throw `F8Error`.
- Independent derived lifetimes: Derived `RecomputedModel` handles share `Arc<CompiledModel>` and remain valid after `compiled.dispose()` until individually disposed.

## 2. Whole-Workbook Markdown (`compiled.toMarkdown`)

Entrypoint: `compiled.toMarkdown(options?)` or `compiled.toMarkdown(detail, options?)` (`ModelMarkdownOptions` in `f8-engine` `.d.ts`).

- Header line: Reports `Sheets: S | Tables: T | Cells: N (M inputs, F formulas, D descriptors, E empty) | Errors: X | Warnings: Y`.
- `sheets` / `tables` allowlist: Strict union filter (`InspectionError` on unknown; invalid array or element types throw `SpecificationError`).
- Empty filter outputs: An empty allowlist emits the header line only, and an empty sheet emits `_(no tables)_`.
- `showIds` (`"values"` only): Defaults to `true` (non-boolean throws `SpecificationError`; ignored elsewhere), appending `[id]` on case-insensitive mismatch and prepending `Row` on descriptor-less tables.

### `detail` Modes (`ModelMarkdownDetail`)

Invalid values throw `SpecificationError`:

| Mode                 | Output                                                                                                                                                                         |
| :------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `"values"` (default) | Compact unpadded GFM tables, bold summary rows, `"—"` for empty measure cells, and scoped `## Runtime Errors` for `severity === "error"`, sorted roots-first                   |
| `"index"`            | Per-table `Columns:` (roles, headers) and `Rows:` (section headers, IDs, labels, summary tags), zero measure values, and scoped `## Runtime Errors` for `severity === "error"` |
| `"layout"`           | 2D `BandInput` -> `LaneInput` -> `Table` geometry map with `## Diagnostics` for layout, print, and hard runtime errors (omits non-layout warnings)                             |

### Inline Geometry Flags (`detail: "layout"`)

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

```ts
using r1 = compiled.recompute({ 'WaccBuild["wacc", "val"]': 0.09 })
using r2 = r1.recompute({ 'Assumptions["margin", "2026E"]': 0.25 })
```

### Pinning & Chaining

- Shared `ModelView` interface: Both `CompiledModel` and `RecomputedModel` expose `recompute`, `value`, `num`, `formatted`, `errors`, `check`, `diagnostics`, and `hasErrors`.
- Pin immutability: Any literal or formula cell can be pinned without mutating base or prior handles.
- Chained barriers: Downstream recomputes preserve earlier pins unless overridden, short-circuiting no-op pins while keeping the pin barrier.
- Value-only overlay: Pass 5 layout (`physicalAddress`, `grid` widths, print scale) and Pass 6a lowered formulas (`excelFormula`) stay frozen from the base compile.
- Base-only operations: `.xlsx` emission and structural inspection stay on `CompiledModel`.
- Multi-scenario workbooks: Compile each scenario freshly and run `check()` to catch layout or scale changes (`PRINT_LOW_SCALE`, `GRID_MEASURE_TEXT_INFLATION`).
- `CheckReport` drill-downs: `recomputed.check().toMarkdown()` renders `toMarkdown("layout")` and `unreferencedInputs` snippets for the base `CompiledModel`, while `diagnostics` runs on either view.

### Override Validation (`CellOverrides`)

- Container & values (`SpecificationError`): `overrides` must be a plain object (`Object.prototype` or `null`) with own enumerable finite `number`, `string`, `boolean`, or `null` values.
- Rejected override values (`SpecificationError`): `undefined`, `NaN`, `±Infinity`, strings `> 32,767` UTF-16 code units, arrays, functions, symbols, `bigint`, boxed primitives, and non-plain or `toJSON` objects.
- Duplicate override keys (`SpecificationError`): Supplying two forms of the same coordinate (`'T["r", "c"]'` and `'T[r, c]'`) fails.
- Coordinate errors: Malformed or missing override coordinates throw `InspectionError`.
- Incremental typing (`F8Error`): Type-changing or `null` overrides re-run Stage A/B checks, failing on static type, runtime `Empty`, or evaluated string `> 32,767` UTF-16.

## 4. `TableAuditor` API and Exports

Opened via `compiled.table(id)` (full properties and method signatures in `f8-engine` `.d.ts`; `rows` contains data rows only and `columns` omits gutters).

### Lookups

- Entity errors: Unknown row or column IDs throw `InspectionError`; `num(row, col)` throws `TypeError` on non-numeric cells.
- Value queries: `value`, `num`, and `formatted` (with optional `opts?.unit`).
- Metadata queries: `formula` returns lowered Excel, `expr` returns `f8` source, `address` returns sheet-local A1, and `cell` returns `TableCellInfo`.
- Row slices: `rowValues(row, cols?)` and `rowNums(row, cols?)` default to `measureColumns`, throwing `SpecificationError` on non-array, sparse, or non-string `cols` before row lookup.

### Table Markdown (`auditor.toMarkdown`)

Entrypoint: `auditor.toMarkdown(options?)` or `auditor.toMarkdown(view, options?)` (`TableMarkdownOptions` in `f8-engine` `.d.ts`). Runtime defaults: `view: "values"`, `showIds: false`, `compact: false`. Invalid `view` throws `SpecificationError`.

| `view`        | Cell rendering                    |
| :------------ | :-------------------------------- |
| `"values"`    | Formatted values (`"—"` empty)    |
| `"formulas"`  | Lowered Excel formula or literal  |
| `"expr"`      | `f8` source expression or literal |
| `"addresses"` | Sheet-local A1 coordinate         |

- Descriptor columns: Only the first rendered `descriptor` column applies row indentation, empty-cell `rowId` fallback, and `[rowId]` suffixing; secondary `descriptor` columns render trimmed values or blank.
- `rows` / `cols` validation: Rejects non-array, sparse, and non-string inputs with `SpecificationError` (`InspectionError` on unknown IDs); `cols` auto-prepends unlisted `descriptor` columns in declaration order.
- `includeSectionHeaders` default: `true` when `rows` is omitted, and `false` when `rows` is passed.
- Subset headers: Passing `includeSectionHeaders: true` with `rows` preserves caller order and duplicates, emitting owning headers on transitions and omitting unmatched headers.
- Formatting flags: `showIds: true` appends `[id]` when normalized display text differs case-insensitively, `compact: true` disables column padding, and `bold`, `subtotal`, and `total` rows render bold.

### Object Export (`auditor.toDict`)

`auditor.toDict(orient: TableOrient = "records")` exports data rows x data cols excluding section headers and gutters (invalid `orient` throws `SpecificationError`):

| `orient`              | Return type                                       | Structure                          |
| :-------------------- | :------------------------------------------------ | :--------------------------------- |
| `"records"` (default) | `Record<string, CellScalarValue>[]`               | `[{ [colId]: scalar }, ...]`       |
| `"dict"`              | `Record<string, CellScalarValue[]>`               | `{ [colId]: [rowValues] }`         |
| `"index"`             | `Record<string, Record<string, CellScalarValue>>` | `{ [rowId]: { [colId]: scalar } }` |
| `"split"`             | `SplitDict`                                       | `{ columns, index, data }`         |

## 5. `EmissionOptions`

Optional object passed to `save` or `emitWorkbook`:

- `valuesOnly?: boolean` (default `false`): Writes evaluated literals instead of live formulas.
- Frozen error cells: Under `valuesOnly: true`, runtime Excel errors emit as literal text `t="s"` (like `"#DIV/0!"`) because `rust_xlsxwriter` lacks a static error-cell API.
- `omitFormulaCache?: boolean` (default `false`): Skips Pass 4 cache writes so `rust_xlsxwriter` emits `<v>0</v>` and Excel recalculates on open.
- Ambiguous cached strings: When `omitFormulaCache` is `false`, string formula outputs like `""`, `"42"`, `"TRUE"`, and `"#N/A"` emit `t="str"` with an empty `<v></v>` cache.
- `strict?: boolean` (default `false`): Throws `EmissionError` before workbook assembly if `hasErrors()` is `true`.
- `title?: string` / `author?: string`: Workbook metadata (`author` defaults to `"f8 Compiler"`).

## 6. Inspection & Diagnostic Types (`f8-engine`)

`CompiledModel`, `RecomputedModel`, factory-only `CheckReport` (returned by `.check()`), and all inspection, diagnostic, and recompute types are exported from `"f8-engine"`. Non-obvious quirks:

- `CellValueDict` tagged union: Raw inspection records (`inspectCell`, `inspectTable`, `inspectSheet`, `precedentsOf`, `dependentsOf`) return `{ Number }`, `{ Text }`, `{ Boolean }`, `"Empty"`, or `{ Error }`.
- `ExcelErrorVariant`: Error payloads carry `"Div0" | "Value" | "Ref" | "Num" | "Na" | "Name"`.
- Unboxing: Call `unboxCellValue(val)` to convert raw payloads to `CellScalarValue` (`compiled.value(...)` and `auditor.value(...)` unbox automatically).
- `TableSummary` axes: `rowCount` includes section headers and row gutters, and `colCount` includes column gutters.
- `TableSummary` cells: `cellCount` equals `formulaCells + emptyCells + descriptorCells + measureInputs` (`dataRows * dataCols`, classified in that precedence order).
- Sparse diagnostic rollups: `ModelSummary.diagnosticsByCode` includes only codes with non-zero counts.
- `SheetCellKind` `"overflow"` vs. `"empty"`: In `inspectSheet`, `"overflow"` marks spanned `grid` descriptor runways (`isDescriptor: true`, `value: "Empty"`, owning `tableId`, `rowId`, `colId`); `"empty"` marks unowned canvas.
- Table keys & addresses: `TableInspection.cells` keys by `'Table["row", "col"]'`; `TableCellInfo.physicalA1` omits sheet prefix (`"C14"`), while `CellInspection.physicalAddress` includes it (`"'Sheet'!C14"`).
- Inspection notes: `TableCellInfo.note` and `RowInspection.note` expose cell and section-header notes.
- Dependency truncation: `DependencyNode.truncation` (`"none" | "already_expanded" | "max_depth"`) marks why children stopped expanding (`already_expanded` takes precedence over `max_depth`); `transitiveCount` reflects full-DAG reachability.
- `maxDepth` bounds (`SpecificationError`): `maxDepth < 1` (or non-integer) or `{ recursive: false, maxDepth > 1 }` throws `SpecificationError`.
