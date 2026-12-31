---
name: f8-modeling
description: >-
  Author, compile, audit, and export financial models with the f8 TypeScript SDK.
  Use when building, inspecting, or debugging f8 models in TypeScript or JavaScript.
---

# f8 Financial Modeling Guide

Deterministic financial model compiler, in-memory WebAssembly evaluator, and TypeScript DSL. Compiles 2D tabular specs into a validated DAG, evaluates formulas in memory, and optionally lowers them to live `.xlsx` workbooks.

## Mental Model

- Hierarchy: `Model` -> `Sheet` -> `Table` -> `Column` / `Row` -> `Cell`, with optional `BandInput` / `LaneInput` 2D sheet placement.
- Vector expansion: `row.expr` broadcasts across `measure` columns; `col.expr` broadcasts down data rows. `role: "descriptor"` columns hold labels and stay isolated from vector formulas and row formats.
- 3-tier specificity: 0D cell override (`cells`, `setCell`, `setCells`) > 1D vector rule (`row`/`col`; `expr` is strict XOR) > defaults. Conflicting `row`/`col` rules or unassigned cells throw `SpecificationError` (see `references/syntax-and-grid.md`).

## Workflow & CLI

1. Initialize (browsers only): Server runtimes (Node.js, Bun, Deno) auto-init WASM synchronously on import; browsers call `await init()` once before `compile()`, `model.compile()`, or `defaultTheme()`.
2. Define: Build `new Model(...)` -> `addSheet` -> `addTable` -> `addColumn` / `addRow`; optionally set 2D bands or page breaks via `sheet.setBands(...)`.
3. Compile: Call `const compiled = model.compile()` (or `compile(manifest, tables)`).
4. Diagnose failures: Catch `F8Error` directly for Pass 4/6a formula, evaluation, conditional-format-type, lowering, WASM init, and disposed-handle errors, or catch specific subclasses (`CycleDetectedError`, `ReferenceResolutionError`, `FormulaParseError`, `SpecificationError`, `InspectionError`, `EmissionError`).
5. Inspect & sweep: Start with `compiled.check()` for bounded triage (pass `{ inputTables: [...] }` to detect unused inputs) and follow `nextAction` via `compiled.diagnostics(...)`, `compiled.toMarkdown("layout", ...)`, or `compiled.unreferencedInputs(...)`.
   - Use `compiled.toMarkdown("values" | "index")` for whole-workbook overviews; drill in via `compiled.errors()`, `compiled.table(id)` (`TableAuditor`), `compiled.num(...)`, `compiled.inspectCell(...)`, or `compiled.precedentsOf(...)` / `dependentsOf(...)`.
   - Run sensitivity sweeps via `compiled.recompute(overrides)` (`RecomputedModel`).
   - Verify `compiled.hasErrors()` is `false` and resolve actionable `compiled.check()` warnings before emitting.
6. Emit & dispose (optional): Write `.xlsx` via `compiled.save(path, options)` or bytes (`Uint8Array`) via `compiled.emitWorkbook(options)` (pass `{ strict: true }` to block emission on runtime errors); free WASM memory on `CompiledModel` and `RecomputedModel` handles via `dispose()` or `using`.

CLI (`f8` or `npx f8`):

- `f8 guide [syntax|layout|functions|audit|all|--all|--list]`: Stream reference docs to stdout.
- `f8 agent init [--dest DIR] [-f|--force]`: Scaffold `.agents/skills/f8-modeling` into workspace.
- `f8 theme init [-f|--force]`: Write default `corporate_navy` theme to `theme.json`.

## Authoring Principles

- Express derived metrics, totals, and ratios as `expr` formulas rather than computing them in TypeScript, preserving live `.xlsx` formulas, input/formula styling, and `recompute()` dependencies.
- Reserve literal `measure` values for inputs (historical actuals, raw data, explicit assumptions) and non-DAG outputs such as `recompute()` sweep tables.
- Link downstream schedules and summary tables to source cells via `expr` (`Assump["tax_rate", "val"]`, `IS["ebitda", @col]`) instead of repeating assumptions across tables or sheets.
- Keep inline numeric literals in `expr` to dimensionless math (`0`, `1`, `2`, unary `-1`, `-2`) and exempt discrete API slots such as `ROUND*` digits, `YEARFRAC` basis, or `DATE` components (full list in `references/auditing-and-repair.md`).
- Store unit conversions, scale shifts, calendar conventions (`10000`, `365`), and assumptions in labeled input cells and reference them via `Table["row", "col"]` so other inline literals do not trigger `FORMULA_HARDCODED_LITERAL`.
- Put intermediate steps in helper rows, columns, or tables instead of host string interpolation or unrolled scalar chains; range functions (`SUM`, `SUMPRODUCT`, `NPV`) emit Excel ranges (`SUM(C5:G5)`), whereas expanded sums lower term-by-term.
- Audit formulas as well as numbers by running `compiled.check()` and checking `compiled.summary()` (`totalMeasureInputs` vs. `totalFormulaCells`) alongside `compiled.table(id).toMarkdown("formulas")` on key tables.

## Core Contracts & Excel Divergences

- Address cells in 2D brackets with bare table ID or `@table` and double-quoted keys (`Table["row", @col]`, `@table["row", col.prev]`, `Table["r1".."r2", @col]`); avoid dot access, unquoted keys, or slices across gutters, section headers, or horizontal `descriptor` columns (`references/syntax-and-grid.md`).
- Write uppercase functions (`SUM`, `XLOOKUP`, `STDEV.S`) and booleans (`TRUE`, `FALSE`), avoiding unary `+`, `&`, `==`, `!=`, malformed dotted names, and unparenthesized chained comparisons (`a = b = c`).
- Use `_` only for intermediate omitted optionals (`PMT(r, n, pv, _, 1)`); drop trailing optionals directly rather than passing `_`.
- Keep the dependency graph acyclic (use closed-form algebra) and avoid implicit coercions between `Number`, `Text`, `Boolean`, and `null`.
- Guard against empty cells in formulas: only sparse `start..end` slices in math/statistical/logical aggregations and unselected lookup slice elements accept empty cells (`NPV`/`IRR`/`XNPV`/`XIRR` require explicit `0.0`), and numeric/statistical/financial aggregations reject `descriptor` columns (`references/functions.md`).
- Use 3-arg `IF(cond, t, f)` with a `Boolean` condition and unify branch arms (`IF`, `CHOOSE`, `IFERROR`, `XLOOKUP`) to one scalar type (`NA()` unifies with any type).
- Avoid omitted Excel functions: volatile/spill functions and `ISBLANK`, `IFS`, `SWITCH`, `IFNA`, `ISNA` are excluded (use `IF`, `CHOOSE`, `IFERROR`, `ISERROR`, and explicit non-empty modeling); `COUNTA`, `*IFS` (`SUMIFS`..`MAXIFS`), `IPMT`..`NOMINAL`, `DAYS`, and legacy/algebraic stat wrappers are also omitted with composition patterns in `references/functions.md`.
- Pass 4-digit years (`1900..=9999`) to `DATE(yyyy, m, d)` with no rollover (use `EDATE`/`EOMONTH`), and avoid wildcard `match_mode = 2` in `XLOOKUP`/`XMATCH`.
- Expect dynamic selectors (`@col`, `@row`, `prev`, `next`) to lower to relative Excel refs in both 0D overrides and 1D rules, while static `Table["r", "c"]` lowers to `$B$5` (`references/syntax-and-grid.md`).
- Store `"percentage"` values as decimals scaled `100x` (`0.05` -> `"5.0%"`), and store `"basis_points"` values unscaled to match Excel (`55` -> `"55 bps"`; storing `0.0055` renders `"0 bps"` and triggers `BASIS_POINTS_ROUNDED_ZERO`).

## Reference Index

Load only the reference needed for the current task:

- `references/syntax-and-grid.md`: 2D coordinate grammar, `Model`/`Sheet`/`Table`/`Cell` builders, `addColumn`/`addRow`/`setCell`/`setCells`, strict input validation, and 3-tier specificity lattice.
- `references/layout-and-styling.md`: Section headers/gutters, `BandInput`/`LaneInput`/`setBands`, `auto`/`grid` modes, `SheetPrintSpecInput`/`HeaderFooterInput`, format presets, styles, shades, currencies, themes, and conditional formatting (`cf`).
- `references/functions.md`: 45 built-in functions, type/empty/`_` omission rules, `_xlfn.` lowering, omitted-function composition patterns, lookup modes, `YEARFRAC` bases, and runtime errors.
- `references/auditing-and-repair.md`: `CompiledModel`, `RecomputedModel`, `CheckReport`, all 16 `DiagnosticCode`s, `unreferencedInputs`, `EmissionOptions`, `TableAuditor`, Markdown/object exports, `f8-engine` types, and `F8Error` hierarchy.
