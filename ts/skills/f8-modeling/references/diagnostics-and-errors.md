# Diagnostics and Errors Reference

## 1. Diagnostics and Error Queries

Exposed on `CompiledModel` (`check`, `diagnostics`, `hasErrors`, and `errors` are also on `RecomputedModel` via `ModelView`; full signatures and option interfaces in `f8-engine` `.d.ts`; for inspection, Markdown, `recompute()`, and `EmissionOptions`, see `references/inspection-and-recompute.md`):

- `check(options?)`: Bounded triage (`{ inputTables? }`) grouping findings by `(code, severity)` with at most 5 targets per item, round-robin across affected tables for cell rules.
- `CheckReport`: Factory-only object returned by `.check()` exposing `status` (`"clean" | "warnings" | "errors"`), counts, `items` (with `rootCount`, `truncatedCount`, `nextAction`), `toMarkdown()`, and `toJSON()`.
- `diagnostics(filter?)`: Returns filtered diagnostics (`{ codes?, severity?, sheets?, tables?, rootsOnly?, inputTables? }`) sorted errors-first, roots-first, then canonical workbook position.
- `diagnostics` filter behavior: `rootsOnly: true` omits only propagated `RUNTIME_ERROR` cascades; unknown sheets or tables throw `InspectionError`, and invalid enum or option inputs throw `SpecificationError`.
- `hasErrors()`: Fast-path check returning `true` iff any `severity === "error"` diagnostic exists (see `RUNTIME_ERROR` below for unpropagated `NA()`).
- `unreferencedInputs(options?)`: Lists non-null `measure` literal cells with zero downstream dependents using the same `sheets` / `tables` union allowlist rules as `toMarkdown` (`references/inspection-and-recompute.md`).
- `errors()`: Returns runtime Excel errors sorted roots-first (`origin`, `rootCauses`) with canonical position tie-breaking.
- `errors()` vs. gating: Includes unpropagated explicit `NA()` warning cells; use `hasErrors()` or `{ strict: true }` to gate hard failures.

## 2. Diagnostic Codes

All 16 `DiagnosticCode` values in canonical order (all non-`RUNTIME_ERROR` codes emit `"warning"`):

| Code                           | Category       | Trigger / rule                                                                                                                                       |
| :----------------------------- | :------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------- |
| `RUNTIME_ERROR`                | Runtime        | Exact AST error-origin tracing; unpropagated explicit `NA()` warns, escalating to `"error"` if propagated (`XLOOKUP`/`XMATCH` `#N/A` always errors). |
| `PRINT_LOW_SCALE`              | Layout & print | Estimated worksheet print scale below `60%`.                                                                                                         |
| `PRINT_PAGE_OVERFLOW`          | Layout & print | Divisible `fit_width` page group `> 0.95` pages, or single-table `(0.95, 1.25]` page orphan tail.                                                    |
| `SUBTITLE_OVERFLOW`            | Layout & print | Table subtitle wider than its lane or sheet runway.                                                                                                  |
| `HEADER_CLIP`                  | Layout & print | Column `group` banner wider than its spanned columns.                                                                                                |
| `GRID_MEASURE_TEXT_INFLATION`  | Layout & print | Measure text cell inflating uniform `grid` width above the non-text floor.                                                                           |
| `AUTO_MIXED_COLUMN_ROLES`      | Layout & print | On `auto` sheets, a `descriptor` column shares a physical column with a `measure` column and strictly widens it.                                     |
| `STACKED_COLUMN_MISALIGNMENT`  | Layout & print | Vertically stacked tables sharing `start_col` and `>= 2` measure IDs (`>= 50%` Jaccard) misalign columns (details below).                            |
| `SUBTOTAL_DOUBLE_COUNT`        | Formula & spec | `SUM` or additive chain double-counts a linear subtotal and positive components (excludes addbacks and roll-forwards).                               |
| `IFERROR_ZERO_IN_DISTRIBUTION` | Formula & spec | Zero-on-error fallback feeds `AVERAGE`, `MEDIAN`, `STDEV.S`, `PERCENTILE.INC` arg 0, or slice / `>= 3`-arg `MIN` (below).                            |
| `DEAD_VECTOR_EXPR`             | Formula & spec | 100%-overridden `row.expr` or `col.expr`, `row.expr` on a 0-measure table, or `descriptor` `col.expr` discarded in Pass 2.                           |
| `FORMULA_COMPLEXITY`           | Formula & spec | Formula exceeds `20` syntactic AST references or `500` lowered UTF-16 code units (including leading `=`).                                            |
| `VECTOR_LITERAL_OVERRIDE`      | Formula & spec | Non-null 0D literal strictly between inherited vector-rule cells on `row.expr` or `col.expr` (0D formula overrides do not bracket).                  |
| `FORMULA_HARDCODED_LITERAL`    | Formula & spec | Numeric literal outside `{0, 1, 2, -1, -2}` and `-0.0` outside exempt slots below (omitted from `toMarkdown("layout")`).                             |
| `BASIS_POINTS_ROUNDED_ZERO`    | Value & format | Finite `"basis_points"` cell with `abs(v) > 1e-9` rounds to `"0 bps"` or `"0.0 bps"` on active `CompiledModel` or `RecomputedModel`.                 |
| `UNREFERENCED_INPUT`           | Opt-in         | Non-null `measure` literal with zero downstream dependents; emitted only when `inputTables` is provided.                                             |

### Rule Details

- `STACKED_COLUMN_MISALIGNMENT`: Applies on `auto` and `grid` sheets using `shared / union >= 0.5`, comparing each table against the highest-overlap earlier sibling.
- `IFERROR_ZERO_IN_DISTRIBUTION`: Matches `IFERROR(..., 0)`, `IF(ISERROR(...), 0, ...)`, `IF(NOT(ISERROR(...)), ..., 0)`, `ROUND*` or `-` wrappers, and single-ref aliases; excludes 2-arg `MIN` clamps.
- `SUBTOTAL_DOUBLE_COUNT`: Excludes accounting addbacks (negative coefficients) and temporal roll-forwards or corkscrews.

### `FORMULA_HARDCODED_LITERAL` Exempt Slots

Direct signed numeric literals in these slots are exempt; compound expressions inside exempt slots are still scanned:

| Function(s)                       | Exempt direct numeric slots |
| :-------------------------------- | :-------------------------- |
| `ROUND`, `ROUNDUP`, `ROUNDDOWN`   | `num_digits`                |
| `PMT`, `PV`, `FV`, `NPER`, `RATE` | `type`                      |
| `IRR`, `XIRR`, `RATE`             | `guess`                     |
| `YEARFRAC`                        | `basis`                     |
| `XLOOKUP`, `XMATCH`               | `match_mode`, `search_mode` |
| `INDEX`                           | `row_num`, `col_num`        |
| `DATE`                            | `year`, `month`, `day`      |
| `PERCENTILE.INC`                  | `k`                         |

## 3. Structured Exception Hierarchy (`F8Error`)

All compiler, evaluation, inspection, and emission errors inherit from `F8Error extends Error` (exported from `"f8-engine"`, full property types in `.d.ts`; `row`, `col`, `tokenOffset`, and `SpecificationError.table` are nullable):

- `F8Error` (`message`): Base class thrown directly on Pass 4 and Pass 6a formula, evaluation, conditional-format target, lowering, WASM sync init, and disposed-handle errors.
- `CycleDetectedError` (`cycle`, `message`): Circular DAG dependency; `cycle` holds the ordered coordinate loop (`['T["a", "c1"]', ...]`).
- `ReferenceResolutionError` (`coordinate`, `targetTable`, `row`, `col`, `message`): Unresolved table, row, or col key, active-axis mismatch, inverted or discontinuous slice, or out-of-bounds offset.
- `FormulaParseError` (`table`, `row`, `col`, `tokenOffset`, `message`): Lexical or syntax error (`tokenOffset` is byte offset, or `null` on EOF).
- `SpecificationError` (`table`, `reason`, `message`): Schema, 3-tier lattice, format, theme, layout, query option (diagnostic, trace, markdown, orient), or `recompute` override violation.
- `SpecificationError` nullable `table`: `table` is `null` for manifest, theme, option, or deserialization errors; override checks reject bad containers, types, duplicates, and non-finite values.
- `InspectionError` (`entity`, `message`): Unknown sheet, table, row, col, or cell, or malformed coordinate in `CompiledModel`, `RecomputedModel`, `TableAuditor`, diagnostics, or `recompute` overrides.
- `EmissionError` (`message`): OpenXML serialization failure, `strict: true` runtime error rejection, or file I/O failure in `save` or `emitWorkbook`.

### Direct `F8Error` Triggers

- Formula structure: Unknown function, arity or `_` omission error, duplicate direct aggregation cell reference, or Excel limits (nesting, string literal, arg count, lowered length).
- Typing & conditional formats: Kind, shape, role, type, or branch-unification mismatch, disallowed empty cell, or post-Pass-4 conditional-format target type or null error.
- Evaluated text cap: Formula-evaluated string exceeding `32,767` UTF-16 code units, including during `recompute()`.
- WASM runtime: Synchronous WASM init failure or any call on a disposed `CompiledModel` or `RecomputedModel` handle.
