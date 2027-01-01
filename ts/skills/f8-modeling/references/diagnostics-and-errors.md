# Diagnostics and Errors Reference

Health-check triage (`CheckReport`), filtered diagnostics, runtime error queries, all 16 `DiagnosticCode` definitions, and the structured `F8Error` exception hierarchy.

## 1. Diagnostics and Error Queries

Exposed on `CompiledModel` (`check`, `diagnostics`, `hasErrors`, and `errors` are also available on `RecomputedModel` via `ModelView`; for cell inspection, Markdown exports, `recompute()`, and `EmissionOptions`, see `references/inspection-and-recompute.md`):

- `check(options?: CheckOptions): CheckReport`: Bounded health-check triage (`{ inputTables?: readonly string[] }`) grouping findings by `(code, severity)` with at most 5 targets per item (round-robin across distinct affected tables for cell-level rules).
  - `CheckReport` properties (factory-only, returned by `.check()`): `status` (`"clean" | "warnings" | "errors"`), `errorCount`, `rootErrorCount`, `warningCount`, `items` (each `CheckItem` includes `rootCount`, `truncatedCount`, and `nextAction`).
  - Rendering & serialization: `report.toMarkdown()`, `report.toJSON()`.
- `diagnostics(filter?: DiagnosticFilter): Diagnostic[]`: Filtered diagnostic list (`{ codes?, severity?, sheets?, tables?, rootsOnly?, inputTables? }`) sorted errors-first, roots-first, then canonical workbook position (`rootsOnly: true` omits only propagated `RUNTIME_ERROR` cascades; `InspectionError` on unknown sheet/table; `SpecificationError` on invalid enum/option).
- `hasErrors(): boolean`: Fast-path check returning `true` iff any `severity === "error"` diagnostic exists (unpropagated explicit `NA()` warnings return `false`).
- `unreferencedInputs(options?: UnreferencedInputsOptions): CellCoordinate[]`: Lists non-null `measure` literal cells with zero downstream dependents (`{ sheets?, tables? }`, same union allowlist rules as `toMarkdown` in `references/inspection-and-recompute.md`).
- `errors(): CellError[]`: Runtime Excel error list sorted roots-first (`origin`, `rootCauses`) with canonical position tie-breaking. Includes unpropagated explicit `NA()` warning cells; use `hasErrors()` or `emitWorkbook({ strict: true })` to gate hard failures.

## 2. Diagnostic Codes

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

## 3. Structured Exception Hierarchy (`F8Error`)

All compiler, evaluation, inspection, and emission errors inherit from `F8Error extends Error` (exported from `"f8-engine"`) with typed properties:

- `F8Error` (`message: string`): Base class; thrown directly on formula validation, evaluation, post-Pass-4 conditional-format target type/null validation, evaluated formula text `> 32,767` UTF-16 (including during `recompute()`), and lowering errors (unknown function, arity/`_` omission, duplicate direct aggregation cell references, Excel formula nesting/string-literal/arg-count/lowered-length limits, kind/shape/role/type/branch-unification mismatch, disallowed empty), WASM sync init failure, or calls on a disposed `CompiledModel` / `RecomputedModel`.
- `CycleDetectedError` (`cycle: readonly string[]`, `message: string`): Circular DAG dependency; `cycle` holds ordered coordinate loop (`['T["a", "c1"]', ...]`).
- `ReferenceResolutionError` (`coordinate: string`, `targetTable: string`, `row: string | null`, `col: string | null`, `message: string`): Unresolved table/row/col key, active axis mismatch, inverted/discontinuous slice, or out-of-bounds `prev`/`next` offset.
- `FormulaParseError` (`table: string`, `row: string | null`, `col: string | null`, `tokenOffset: number | null`, `message: string`): Lexical or syntax error (`tokenOffset` is byte offset, or `null` on EOF).
- `SpecificationError` (`table: string | null`, `reason: string`, `message: string`): Schema, 3-tier lattice, formatting, theme, spatial layout, invalid diagnostic/trace/markdown/orient option, or `recompute` override container/type/duplicate/non-finite violation (`table: null` for manifest/theme/option/deserialization errors).
- `InspectionError` (`entity: string`, `message: string`): Unknown sheet/table/row/col/cell or malformed coordinate in `CompiledModel`, `RecomputedModel`, `TableAuditor`, diagnostics, or `recompute` overrides.
- `EmissionError` (`message: string`): OpenXML serialization failure, `strict: true` runtime error rejection, or file I/O failure in `save` / `emitWorkbook`.
