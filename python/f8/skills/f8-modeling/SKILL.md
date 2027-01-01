---
name: f8-modeling
description: >-
  Author, compile, audit, and export financial models with the f8 Python SDK.
  Use when building, inspecting, or debugging f8 models in Python.
  Do not use for editing existing .xlsx files directly with openpyxl/exceljs or for the f8 TypeScript SDK.
---

# f8 Financial Modeling Guide

Deterministic financial model compiler, in-memory evaluator, and Python DSL. Compiles 2D tabular specs into a validated DAG, evaluates formulas in memory, and optionally lowers them to live `.xlsx` workbooks.

## Mental Model

- Hierarchy: `Model` -> `Sheet` -> `Table` -> `Column` / `Row` -> `Cell`, with optional `Band` / `Lane` 2D sheet placement.
- Vector expansion: `row.expr` broadcasts across `measure` columns, and `col.expr` broadcasts down data rows.
- Descriptor isolation: `role="descriptor"` columns hold labels and stay isolated from vector formulas and row formats.
- 3-tier specificity: 0D cell override (`cells`, `set_cell`, `set_cells`) overrides 1D `row` XOR `col` rules and defaults; conflicts or unassigned cells raise `SpecificationError` (`references/syntax-and-grid.md`).

## Workflow & CLI

1. Build `Model` -> `add_sheet` -> `add_table` -> `add_column` / `add_row` using `references/syntax-and-grid.md`, `references/layout-and-print.md`, and `references/styling-and-formatting.md`.
2. Compile with `compiled = model.compile()` or `f8.compile(manifest, tables)`.
3. Catch `F8Error` or its subclasses (`references/diagnostics-and-errors.md`) for compile, evaluation, conditional-format, and lowering failures.
4. Call `compiled.check()` for bounded triage (pass `input_tables=[...]` for unused inputs) and follow `next_action` via `diagnostics(...)`, `to_markdown("layout")`, or `unreferenced_inputs(...)` (`references/diagnostics-and-errors.md`).
5. Inspect outputs via `to_markdown("values" | "index")`, `errors()`, `table(id)`, `num(...)`, `inspect_cell(...)`, or `precedents_of(...)` / `dependents_of(...)` (`references/inspection-and-recompute.md`).
6. Run sensitivity sweeps via `compiled.recompute(overrides)` (`RecomputedModel`; `references/inspection-and-recompute.md`).
7. Gate emission with `{"strict": True}` (`EmissionError` only on `has_errors()`); default `strict=False` writes runtime errors (text under `values_only`), and `check()` warnings never block.
8. Write `.xlsx` via `compiled.save(path, options=...)` or `compiled.emit_workbook(options=...)` (`references/inspection-and-recompute.md`).

### CLI (`f8` or `python -m f8`)

- `f8 guide [syntax|layout|functions|audit|all|--all|--list]`: Stream reference docs to stdout.
- `f8 agent init [--dest DIR] [-f|--force]`: Scaffold `.agents/skills/f8-modeling` into workspace.
- `f8 theme init [-f|--force]`: Write default `corporate_navy` theme to `theme.json`.

## Authoring Principles

- Express derived metrics, totals, and linked values as `expr` formulas rather than computing or copying literals in Python.
- Literal `measure` cells style as `input_text`, count as `measure_inputs`, and create no DAG edges for `recompute()` or live Excel propagation.
- Placing a literal between inherited vector-formula cells triggers `VECTOR_LITERAL_OVERRIDE`, and unlinked source cells in `input_tables` trigger opt-in `UNREFERENCED_INPUT`.
- Compilation permits finite numeric literals, while values outside `{0, 1, 2, -1, -2}` and `-0.0` outside exempt slots emit non-blocking `FORMULA_HARDCODED_LITERAL` (`references/diagnostics-and-errors.md`).
- Move formula constants into labeled `Table["row", "col"]` input cells to clear `FORMULA_HARDCODED_LITERAL` and enable `recompute()` overrides.
- Avoid interpolating computed numbers into `expr`; interpolation drops DAG edges and emits `FORMULA_HARDCODED_LITERAL` for non-exempt literals.
- Split long unrolled chains into helpers or range slices (`SUM`, `SUMPRODUCT`, `NPV`) to stay within `FORMULA_COMPLEXITY` (`> 20` refs, `> 500` UTF-16).
- Keep formulas within hard `F8Error` limits: `64` nesting depth, `255` arguments per call, and `8,192` lowered UTF-16 code units.

## Core Contracts & Excel Divergences

- 2D addressing: Use bare table ID or `@table` with double-quoted keys (`Table["row", @col]`); dot access or unquoted keys raise `FormulaParseError` (`references/syntax-and-grid.md`).
- Slice contiguity: Discontinuous slices or horizontal `descriptor` slices raise `ReferenceResolutionError` (`references/syntax-and-grid.md`).
- Casing and operators: Write uppercase functions and booleans (`SUM`, `TRUE`, `FALSE`); lowercase names, unary `+`, `&`, `==`, `!=`, malformed dots, or chained comparisons raise `FormulaParseError` (`references/syntax-and-grid.md`).
- Omitted optionals: Use `_` only for intermediate optionals (`PMT(r, n, pv, _, 1)`); outside calls it raises `FormulaParseError`, and required or trailing `_` raises `F8Error` (`references/functions.md`).
- DAG and typing: Circular dependencies raise `CycleDetectedError` (use closed-form algebra); cross-type or empty operands have no implicit coercion and raise `F8Error` (`references/functions.md`).
- Empty and role policies: Empty scalar or cash-flow cells and `descriptor` columns in numeric, statistical, or financial aggregations raise `F8Error` (`references/functions.md`).
- Branching: Use 3-arg `IF(cond, t, f)` with a `Boolean` condition and monomorphic branch arms; `NA()` unifies with any scalar type (`references/functions.md`).
- Omitted Excel functions: Volatile, dynamic-array spill, `ISBLANK`..`ISNA`, `COUNTA`, `*IFS`, `IPMT`..`NOMINAL`, `DAYS`, and legacy statistical aliases raise `F8Error` (Section 9 of `references/functions.md`).
- Dates and lookups: `DATE` evaluates to `#NUM!` outside `1900..=9999` or on rollovers (use `EDATE` or `EOMONTH`), and wildcard `match_mode = 2` evaluates to `#VALUE!` (`references/functions.md`).
- A1 lowering: Dynamic selectors (`@col`, `@row`, `prev`, `next`) lower to relative Excel refs on 0D and 1D rules; static `Table["r", "c"]` lowers to `$B$5` (`references/syntax-and-grid.md`).
- Scaling: Store `"percentage"` scaled `100x` (`0.05` -> `"5.0%"`) and `"basis_points"` unscaled (`55` -> `"55 bps"`; `0.0055` triggers `BASIS_POINTS_ROUNDED_ZERO`; `references/styling-and-formatting.md`, `references/diagnostics-and-errors.md`).

## Reference Index

Load only the reference needed for the current task:

- When defining models, sheets, tables, 0D overrides, 2D selectors, or checking 3-tier specificity and validation: read `references/syntax-and-grid.md`.
- When configuring section headers, gutters, 2D `Band` / `Lane` `set_bands` placement, `auto` or `grid` sizing, or `PrintSetup` page breaks: read `references/layout-and-print.md`.
- When choosing `FormatPreset`, `SemanticStyle`, `Shade`, `CurrencyCode`, inline or file `ThemeInput`, or conditional formatting (`cf`): read `references/styling-and-formatting.md`.
- When writing formulas with the 45 built-ins, checking type, empty, role, or `_` rules, `_xlfn.` lowering, lookup modes, `YEARFRAC` bases, or omitted functions: read `references/functions.md`.
- When inspecting `CompiledModel` outputs, exporting Markdown or `TableAuditor` views, running `RecomputedModel` sweeps, configuring `EmissionOptions`, or handling `f8.types` inspection schemas: read `references/inspection-and-recompute.md`.
- When diagnosing `F8Error` subclasses, triaging `CheckReport` (`check()`) or `diagnostics()`, checking `unreferenced_inputs()`, or reviewing all 16 `DiagnosticCode`s and `FORMULA_HARDCODED_LITERAL` exempt slots: read `references/diagnostics-and-errors.md`.
