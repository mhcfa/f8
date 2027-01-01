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
- Vector expansion: `row.expr` broadcasts across `measure` columns; `col.expr` broadcasts down data rows. `role: "descriptor"` columns hold labels and stay isolated from vector formulas and row formats.
- 3-tier specificity: 0D cell override (`cells`, `setCell`, `setCells`) > 1D vector rule (`row`/`col`; `expr` is strict XOR) > defaults. Conflicting `row`/`col` rules or unassigned cells throw `SpecificationError` (see `references/syntax-and-grid.md`).

## Workflow & CLI

1. Initialize (browsers only): Server runtimes (Node.js, Bun, Deno) auto-init WASM synchronously on import; browsers call `await init()` once before `compile()`, `model.compile()`, or `defaultTheme()`.
2. Define: Build `new Model(...)` -> `addSheet` -> `addTable` -> `addColumn` / `addRow` (`references/syntax-and-grid.md`); optionally set 2D bands, layout/print setup (`references/layout-and-print.md`), or formats, themes, and conditional formats (`references/styling-and-formatting.md`).
3. Compile: Call `const compiled = model.compile()` (or `compile(manifest, tables)`).
4. Diagnose failures: Catch `F8Error` directly for Pass 4/6a formula, evaluation, conditional-format-type, lowering, WASM sync init, and disposed-handle errors (browser `await init()` rejections propagate unwrapped), or catch specific subclasses (`CycleDetectedError`, `ReferenceResolutionError`, `FormulaParseError`, `SpecificationError`, `InspectionError`, `EmissionError`; see `references/diagnostics-and-errors.md`).
5. Inspect & sweep: Use `compiled.check()` for bounded triage (pass `{ inputTables: [...] }` to detect unused inputs) and follow `nextAction` via `compiled.diagnostics(...)`, `compiled.toMarkdown("layout", ...)`, or `compiled.unreferencedInputs(...)` (`references/diagnostics-and-errors.md`).
   - Use `compiled.toMarkdown("values" | "index")` for whole-workbook overviews; drill in via `compiled.errors()`, `compiled.table(id)` (`TableAuditor`), `compiled.num(...)`, `compiled.inspectCell(...)`, or `compiled.precedentsOf(...)` / `dependentsOf(...)` (`references/inspection-and-recompute.md`).
   - Run sensitivity sweeps via `compiled.recompute(overrides)` (`RecomputedModel`; `references/inspection-and-recompute.md`).
   - Default emission (`strict: false`) writes runtime error cells into `.xlsx` (or literal text strings under `valuesOnly`); `{ strict: true }` blocks emission (`EmissionError`) only when `compiled.hasErrors()` is `true`, while `compiled.check()` warnings are non-blocking diagnostics you can optionally review before emitting.
6. Emit & dispose (optional): Write `.xlsx` via `compiled.save(path, options)` or bytes (`Uint8Array`) via `compiled.emitWorkbook(options)` (pass `{ strict: true }` to block emission on runtime errors; see `EmissionOptions` in `references/inspection-and-recompute.md`); free WASM memory on `CompiledModel` and `RecomputedModel` handles via `dispose()` or `using`.

### CLI (`f8` or `npx f8`)

- `f8 guide [syntax|layout|functions|audit|all|--all|--list]`: Stream reference docs to stdout.
- `f8 agent init [--dest DIR] [-f|--force]`: Scaffold `.agents/skills/f8-modeling` into workspace.
- `f8 theme init [-f|--force]`: Write default `corporate_navy` theme to `theme.json`.

## Authoring Principles

- Express derived metrics, totals, and linked values as `expr` formulas rather than computing or repeating literals in TypeScript: literal `measure` cells style as `input_text`, count as `measureInputs`, trigger the non-blocking `VECTOR_LITERAL_OVERRIDE` warning between inherited vector-formula cells, and create no DAG edges (so `recompute()` pins and live Excel edits do not propagate to repeated copies, and unlinked source cells in `inputTables` trigger opt-in `UNREFERENCED_INPUT` warnings).
- Compilation permits any finite numeric literal in `expr`, while literals outside `{0, 1, 2, -1, -2}` (and `-0.0`) outside exempt discrete API slots (full list in `references/diagnostics-and-errors.md`) emit the non-blocking `FORMULA_HARDCODED_LITERAL` warning; moving constants or assumptions into labeled input cells referenced via `Table["row", "col"]` clears the warning and enables `recompute()` overrides.
- Avoid interpolating computed numbers into `expr` (drops DAG dependencies and triggers the non-blocking `FORMULA_HARDCODED_LITERAL` warning for non-exempt literals), and split large unrolled chains into helper rows, columns, or range slices (`SUM`, `SUMPRODUCT`, `NPV` emit Excel ranges like `SUM(C5:G5)` rather than term-by-term formulas) to stay within the non-blocking `FORMULA_COMPLEXITY` warning (`> 20` AST refs or `> 500` lowered UTF-16 code units) and hard `F8Error` limits (`64` nesting, `255` args, `8,192` UTF-16).

## Core Contracts & Excel Divergences

- Address cells in 2D brackets with bare table ID or `@table` and double-quoted keys (`Table["row", @col]`, `Table["r1".."r2", @col]`); dot access or unquoted keys throw `FormulaParseError`, and discontinuous or horizontal-`descriptor` slices throw `ReferenceResolutionError` (`references/syntax-and-grid.md`).
- Write uppercase functions and booleans (`SUM`, `TRUE`, `FALSE`); lowercase names, unary `+`, `&`, `==`, `!=`, malformed dotted names, and unparenthesized chained comparisons throw `FormulaParseError` (`references/syntax-and-grid.md`).
- Use `_` only for intermediate omitted optionals (`PMT(r, n, pv, _, 1)`); `_` outside call arguments throws `FormulaParseError` (`references/syntax-and-grid.md`), and passing `_` for required or trailing optionals throws `F8Error` (`references/functions.md`).
- Circular dependencies throw `CycleDetectedError` (use closed-form algebra), and cross-type or empty operands have no implicit coercion and throw `F8Error` (`references/functions.md`).
- Empty cells in scalar slots or cash-flow/date slices and `descriptor` columns in numeric/statistical/financial aggregations throw `F8Error` (see empty and role policies in `references/functions.md`).
- Use 3-arg `IF(cond, t, f)` with a `Boolean` condition and unify branch arms (`IF`, `CHOOSE`, `IFERROR`, `XLOOKUP`) to one scalar type (`NA()` unifies with any type; `references/functions.md`).
- Omitted Excel functions (volatile/spill functions, `ISBLANK`..`ISNA`, `COUNTA`/`*IFS`, `IPMT`..`NOMINAL`, `DAYS`, and legacy statistical wrappers) throw `F8Error`; see Section 9 of `references/functions.md` for replacements and composition patterns.
- `DATE(yyyy, m, d)` evaluates to runtime `#NUM!` for years outside `1900..=9999` or rollovers (use `EDATE`/`EOMONTH`), and `XLOOKUP`/`XMATCH` wildcard `match_mode = 2` evaluates to runtime `#VALUE!` (`references/functions.md`).
- Expect dynamic selectors (`@col`, `@row`, `prev`, `next`) to lower to relative Excel refs across both 0D overrides and 1D rules, while static `Table["r", "c"]` lowers to `$B$5` (`references/syntax-and-grid.md`).
- Store `"percentage"` values as decimals scaled `100x` (`0.05` -> `"5.0%"`), and store `"basis_points"` values unscaled to match Excel (`55` -> `"55 bps"`; storing `0.0055` renders `"0 bps"` and triggers `BASIS_POINTS_ROUNDED_ZERO`; see `references/styling-and-formatting.md` and `references/diagnostics-and-errors.md`).

## Reference Index

Load only the reference needed for the current task:

- When defining models, sheets, tables, 0D cell overrides, 2D formula selectors, or checking 3-tier specificity and input validation: read `references/syntax-and-grid.md`.
- When configuring section headers, gutters, 2D `BandInput`/`LaneInput`/`setBands` placement, `auto`/`grid` sizing, or `SheetPrintSpecInput`/`HeaderFooterInput` page breaks: read `references/layout-and-print.md`.
- When choosing `FormatPreset`, `SemanticStyle`, `Shade`, `CurrencyCode`, inline or file `ThemeInput`, or conditional formatting (`cf`): read `references/styling-and-formatting.md`.
- When writing formulas with the 45 built-in functions, checking type/empty/role/`_` rules, `_xlfn.` lowering, lookup modes, `YEARFRAC` bases, runtime errors, or omitted-function replacements: read `references/functions.md`.
- When inspecting `CompiledModel` outputs, exporting Markdown or `TableAuditor` views, running `RecomputedModel` sensitivity sweeps, configuring `EmissionOptions`, or handling `f8-engine` inspection types: read `references/inspection-and-recompute.md`.
- When diagnosing compile or runtime `F8Error` subclasses, triaging `CheckReport` (`check()`) or `diagnostics()`, checking `unreferencedInputs()`, or reviewing all 16 `DiagnosticCode`s (including `FORMULA_HARDCODED_LITERAL` exempt slots): read `references/diagnostics-and-errors.md`.
