---
name: f8-modeling
description: >-
  Author, compile, audit, and export financial models with the f8 TypeScript SDK.
  Use when building, inspecting, or debugging f8 models in TypeScript or JavaScript.
  Do not use for editing existing .xlsx files directly with openpyxl/exceljs or for the f8 Python SDK.
---

# f8 Financial Modeling Guide

Deterministic financial model compiler, in-memory WebAssembly evaluator, and TypeScript DSL. Compiles 2D tabular specs into a validated DAG, evaluates formulas in memory, and optionally lowers them to live `.xlsx` workbooks.

## Mental Model

- Hierarchy: `Model` -> `Sheet` -> `Table` -> `Column` / `Row` -> `Cell`, with optional `BandInput` / `LaneInput` 2D sheet placement.
- Vector expansion: `row.expr` broadcasts across `measure` columns, and `col.expr` broadcasts down data rows.
- Descriptor isolation: `role: "descriptor"` columns hold labels and stay isolated from vector formulas and row formats.
- 3-tier specificity: 0D cell override (`cells`, `setCell`, `setCells`) overrides 1D `row` XOR `col` rules and defaults; conflicts or unassigned cells throw `SpecificationError` (`references/syntax-and-grid.md`).

## Workflow & CLI

1. Call `await init()` once in browsers before `compile()`, `model.compile()`, or `defaultTheme()`; Node.js, Bun, and Deno auto-initialize WASM synchronously on import.
2. Build `new Model(...)` -> `addSheet` -> `addTable` -> `addColumn` / `addRow` using `references/syntax-and-grid.md`, `references/layout-and-print.md`, and `references/styling-and-formatting.md`.
3. Compile with `const compiled = model.compile()` or `compile(manifest, tables)`.
4. Catch `F8Error` or its subclasses (`references/diagnostics-and-errors.md`) for compile, evaluation, WASM sync init, and disposed-handle failures; browser `await init()` rejections propagate unwrapped.
5. Call `compiled.check()` for bounded triage (pass `{ inputTables: [...] }` for unused inputs) and follow `nextAction` via `diagnostics(...)`, `toMarkdown("layout")`, or `unreferencedInputs(...)` (`references/diagnostics-and-errors.md`).
6. Inspect outputs via `toMarkdown("values" | "index")`, `errors()`, `table(id)`, `num(...)`, `inspectCell(...)`, or `precedentsOf(...)` / `dependentsOf(...)` (`references/inspection-and-recompute.md`).
7. Run sensitivity sweeps via `compiled.recompute(overrides)` (`RecomputedModel`; `references/inspection-and-recompute.md`).
8. Gate emission with `{ strict: true }` (`EmissionError` only on `hasErrors()`); default `strict: false` writes runtime errors (text under `valuesOnly`), and `check()` warnings never block.
9. Write `.xlsx` via `compiled.save(path, options)` or `compiled.emitWorkbook(options)` and free WASM handles with `dispose()` or `using` (`references/inspection-and-recompute.md`).

### CLI (`f8` or `npx f8`)

- `f8 guide [syntax|layout|functions|audit|all|--all|--list]`: Stream reference docs to stdout.
- `f8 agent init [--dest DIR] [-f|--force]`: Scaffold `.agents/skills/f8-modeling` into workspace.
- `f8 theme init [-f|--force]`: Write default `corporate_navy` theme to `theme.json`.

## Recommended Conventions

- Live formulas over host pre-computation: Express derived metrics, totals, ratios, and cross-table or cross-sheet links (`Assump["tax_rate", "val"]`, `IS["ebitda", @col]`) as `expr` formulas rather than computing or copying values in TypeScript.
- Literal boundary: Reserve literal `measure` cells for historical actuals, raw data, explicit assumptions, and non-DAG outputs such as `recompute()` sweep tables; literals style as `input_text`, create no DAG edges, and can trigger `VECTOR_LITERAL_OVERRIDE` or opt-in `UNREFERENCED_INPUT`.
- Named constants over inline literals: Put assumptions, unit conversions, scale shifts, and calendar conventions (`10000`, `365`) in labeled `Table["row", "col"]` input cells rather than inline literals or string interpolation; keep only dimensionless math (`0`, `1`, `2`, `-1`, `-2`) and exempt API slots inline to avoid `FORMULA_HARDCODED_LITERAL` (`references/diagnostics-and-errors.md`).
- Helpers and range slices: Put multi-step logic in helper rows, columns, or tables and prefer range slices (`SUM`, `SUMPRODUCT`, `NPV`) over unrolled scalar chains; `f8` lowers verbatim, so slices emit Excel ranges (`SUM(C5:G5)`) and stay within `FORMULA_COMPLEXITY` (`> 20` refs, `> 500` UTF-16).
- Pre-emission formula audit: Before emitting `.xlsx`, run `compiled.check()` with `inputTables` where relevant, confirm `compiled.hasErrors()` is `false`, resolve actionable warnings, and spot-check `compiled.summary()` (`totalMeasureInputs` vs. `totalFormulaCells`) alongside `compiled.table(id).toMarkdown("formulas")` on key tables.

## Core Contracts & Excel Divergences

- 2D addressing: Use bare table ID or `@table` with double-quoted keys (`Table["row", @col]`); dot access or unquoted keys throw `FormulaParseError` (`references/syntax-and-grid.md`).
- Slice contiguity: Discontinuous slices or horizontal `descriptor` slices throw `ReferenceResolutionError` (`references/syntax-and-grid.md`).
- Casing and operators: Write uppercase functions and booleans (`SUM`, `TRUE`, `FALSE`); lowercase names, unary `+`, `&`, `==`, `!=`, malformed dots, or chained comparisons throw `FormulaParseError` (`references/syntax-and-grid.md`).
- Omitted optionals: Use `_` only for intermediate optionals (`PMT(r, n, pv, _, 1)`); outside calls it throws `FormulaParseError`, and required or trailing `_` throws `F8Error` (`references/functions.md`).
- DAG and typing: Circular dependencies throw `CycleDetectedError` (use closed-form algebra); cross-type or empty operands have no implicit coercion and throw `F8Error` (`references/functions.md`).
- Empty and role policies: Empty scalar or cash-flow cells and `descriptor` columns in numeric, statistical, or financial aggregations throw `F8Error` (`references/functions.md`).
- Branching: Use 3-arg `IF(cond, t, f)` with a `Boolean` condition and monomorphic branch arms; `NA()` unifies with any scalar type (`references/functions.md`).
- Omitted Excel functions: Volatile, dynamic-array spill, `ISBLANK`..`ISNA`, `COUNTA`, `*IFS`, `IPMT`..`NOMINAL`, `DAYS`, and legacy statistical aliases throw `F8Error` (Section 9 of `references/functions.md`).
- Dates and lookups: `DATE` evaluates to `#NUM!` outside `1900..=9999` or on rollovers (use `EDATE` or `EOMONTH`), and wildcard `match_mode = 2` evaluates to `#VALUE!` (`references/functions.md`).
- A1 lowering: Dynamic selectors (`@col`, `@row`, `prev`, `next`) lower to relative Excel refs on 0D and 1D rules; static `Table["r", "c"]` lowers to `$B$5` (`references/syntax-and-grid.md`).
- Formula limits: Exceeding `64` nesting depth, `255` arguments per call, or `8,192` lowered UTF-16 code units throws `F8Error` (`references/functions.md`).
- Scaling: Store `"percentage"` scaled `100x` (`0.05` -> `"5.0%"`) and `"basis_points"` unscaled (`55` -> `"55 bps"`; `0.0055` triggers `BASIS_POINTS_ROUNDED_ZERO`; `references/styling-and-formatting.md`, `references/diagnostics-and-errors.md`).

## Reference Index

Load only the reference needed for the current task:

- When defining models, sheets, tables, 0D overrides, 2D selectors, or checking 3-tier specificity and validation: read `references/syntax-and-grid.md`.
- When configuring section headers, gutters, 2D `BandInput` / `LaneInput` `setBands` placement, `auto` or `grid` sizing, or `SheetPrintSpecInput` page breaks: read `references/layout-and-print.md`.
- When choosing `FormatPreset`, `SemanticStyle`, `Shade`, `CurrencyCode`, inline or file `ThemeInput`, or conditional formatting (`cf`): read `references/styling-and-formatting.md`.
- When writing formulas with the 45 built-ins, checking type, empty, role, or `_` rules, `_xlfn.` lowering, lookup modes, `YEARFRAC` bases, or omitted functions: read `references/functions.md`.
- When inspecting `CompiledModel` outputs, exporting Markdown or `TableAuditor` views, running `RecomputedModel` sweeps, configuring `EmissionOptions`, or handling `f8-engine` inspection types: read `references/inspection-and-recompute.md`.
- When diagnosing `F8Error` subclasses, triaging `CheckReport` (`check()`) or `diagnostics()`, checking `unreferencedInputs()`, or reviewing all 16 `DiagnosticCode`s and `FORMULA_HARDCODED_LITERAL` exempt slots: read `references/diagnostics-and-errors.md`.
