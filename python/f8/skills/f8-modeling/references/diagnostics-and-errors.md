# Diagnostics and Errors Reference

Health-check triage (`CheckReport`), filtered diagnostics, runtime error queries, all 16 `DiagnosticCode` definitions, and the structured `F8Error` exception hierarchy.

## 1. Diagnostics and Error Queries

Exposed on `CompiledModel` (`check`, `diagnostics`, `has_errors`, and `errors` are also available on `RecomputedModel` via `ModelView`; for cell inspection, Markdown exports, `recompute()`, and `EmissionOptions`, see `references/inspection-and-recompute.md`):

- `check(*, input_tables: Sequence[str] | None = None) -> CheckReport`: Bounded health-check triage grouping findings by `(code, severity)` with at most 5 targets per item (round-robin across distinct affected tables for cell-level rules).
  - `CheckReport` attributes (factory-only frozen value-equality object returned by `.check()`): `status` (`"clean" | "warnings" | "errors"`), `error_count`, `root_error_count`, `warning_count`, `items` (each `CheckItem` includes `root_count`, `truncated_count`, and `next_action`).
  - Rendering & serialization: `report.to_markdown()`, `report.to_dict()`, `_repr_markdown_()`.
- `diagnostics(*, codes: Sequence[DiagnosticCode] | None = None, severity: DiagnosticSeverity | None = None, sheets: Sequence[str] | None = None, tables: Sequence[str] | None = None, roots_only: bool = False, input_tables: Sequence[str] | None = None) -> list[Diagnostic]`: Filtered diagnostic list sorted errors-first, roots-first, then canonical workbook position (`roots_only=True` omits only propagated `RUNTIME_ERROR` cascades; `InspectionError` on unknown sheet/table; `SpecificationError` on invalid enum/option).
- `has_errors() -> bool`: Fast-path check returning `True` iff any `severity == "error"` diagnostic exists (unpropagated explicit `NA()` warnings return `False`).
- `unreferenced_inputs(*, sheets: Sequence[str] | None = None, tables: Sequence[str] | None = None) -> list[CellCoordinate]`: Lists non-null `measure` literal cells with zero downstream dependents (same union allowlist rules as `to_markdown` in `references/inspection-and-recompute.md`).
- `errors() -> list[CellError]`: Runtime Excel error list sorted roots-first (`origin`, `root_causes`) with canonical position tie-breaking. Includes unpropagated explicit `NA()` warning cells; use `has_errors()` or `EmissionOptions(strict=True)` to gate hard failures.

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
  - `FORMULA_HARDCODED_LITERAL`: Formula contains a numeric literal outside `{0, 1, 2, -1, -2}` (and `-0.0`) outside an exempt discrete API slot (non-blocking warning, omitted from `to_markdown("layout")`).
    - Exempt direct signed numeric literal slots: `ROUND`/`ROUNDUP`/`ROUNDDOWN` `num_digits`, `PMT`/`PV`/`FV`/`NPER`/`RATE` `type`, `IRR`/`XIRR`/`RATE` `guess`, `YEARFRAC` `basis`, `XLOOKUP`/`XMATCH` `match_mode`/`search_mode`, `INDEX` `row_num`/`col_num`, `DATE` `year`/`month`/`day`, and `PERCENTILE.INC` `k` (compound expressions inside exempt slots are still scanned).
- Value & format:
  - `BASIS_POINTS_ROUNDED_ZERO`: Finite numeric cell formatted as `"basis_points"` has `|v| > 1e-9` yet rounds to zero at its resolved `decimals` (rendering `"0 bps"` / `"0.0 bps"`), evaluated against active values on both `CompiledModel` and `RecomputedModel`.
- Opt-in:
  - `UNREFERENCED_INPUT`: Non-null `measure` literal with zero downstream dependents; emitted only when `input_tables` is provided.

## 3. Structured Exception Hierarchy (`F8Error`)

All compiler, evaluation, inspection, and emission errors inherit from `F8Error(Exception)` with typed attributes:

- `F8Error` (`message: str`): Base class; raised directly on formula validation, evaluation, post-Pass-4 conditional-format target type/null validation, evaluated formula text `> 32,767` UTF-16 (including during `recompute()`), and lowering errors (unknown function, arity/`_` omission, duplicate direct aggregation cell references, Excel formula nesting/string-literal/arg-count/lowered-length limits, kind/shape/role/type/branch-unification mismatch, disallowed empty).
- `CycleDetectedError` (`cycle: list[str]`, `message: str`): Circular DAG dependency; `cycle` holds ordered coordinate loop (`['T["a", "c1"]', ...]`).
- `ReferenceResolutionError` (`coordinate: str`, `target_table: str`, `row: str | None`, `col: str | None`, `message: str`): Unresolved table/row/col key, active axis mismatch, inverted/discontinuous slice, or out-of-bounds `prev`/`next` offset.
- `FormulaParseError` (`table: str`, `row: str | None`, `col: str | None`, `token_offset: int | None`, `message: str`): Lexical or syntax error (`token_offset` is byte offset, or `None` on EOF).
- `SpecificationError` (`table: str | None`, `reason: str`, `message: str`): Schema, 3-tier lattice, formatting, theme, spatial layout, invalid diagnostic/trace/`to_markdown` query option, or `recompute` override container/type/duplicate/non-finite violation (`table=None` for manifest/theme/option/deserialization errors).
- `InspectionError` (`entity: str`, `message: str`): Unknown sheet/table/cell or malformed coordinate in `CompiledModel` / `RecomputedModel` inspection, diagnostics, or `recompute` overrides.
- `EmissionError` (`message: str`): OpenXML serialization failure, `strict=True` runtime error rejection, or file I/O failure in `save` / `emit_workbook`.
