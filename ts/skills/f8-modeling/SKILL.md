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

1. Initialize (browsers only): Server runtimes (Node.js, Bun, Deno) auto-init WASM synchronously on import; browsers call `await init()` once before compilation.
2. Define: Build `new Model(...)` -> `addSheet` -> `addTable` -> `addColumn` / `addRow`; optionally set 2D bands/page breaks via `sheet.setBands(...)`.
3. Compile: Call `const compiled = model.compile()` (or `compile(manifest, tables)`).
4. Inspect & sweep: Start with `compiled.check()` for bounded triage (pass `{ inputTables: [...] }` to catch unused inputs), follow `nextAction` via `compiled.diagnostics(...)` or `compiled.toMarkdown("layout" | "values" | "index")`, drill in via `compiled.errors()`, `compiled.table(id)` (`TableAuditor`), `compiled.num(...)`, `compiled.inspectCell(...)`, or `compiled.precedentsOf(...)` / `dependentsOf(...)`, and run sensitivity sweeps via `compiled.recompute(overrides)` (`RecomputedModel`).
5. Diagnose: Catch `F8Error` subclasses (`CycleDetectedError`, `ReferenceResolutionError`, `FormulaParseError`, `SpecificationError`, `InspectionError`, `EmissionError`).
6. Emit (optional): Write `.xlsx` via `compiled.save(path, options)` or bytes (`Uint8Array`) via `compiled.emitWorkbook(options)`; free WASM memory on `CompiledModel` and `RecomputedModel` handles via `dispose()` or `using`.

CLI (`f8` or `npx f8`):

- `f8 guide [syntax|layout|functions|audit|all|--all|--list]`: Stream reference docs to stdout.
- `f8 agent init [--dest DIR] [-f|--force]`: Scaffold `.agents/skills/f8-modeling` into workspace.
- `f8 theme init [-f|--force]`: Write default `corporate_navy` theme to `theme.json`.

## Authoring Principles

- Formulas over host pre-computation: Express derived metrics, totals, and ratios as `expr` formulas rather than computing them in TypeScript, preserving live `.xlsx` formulas, input/formula styling, and `recompute()` dependencies. Reserve literal `measure` values for inputs (historical actuals, raw data, explicit assumptions) and non-DAG outputs such as `recompute()` sweep tables.
- Single-source linking: Link downstream schedules and summary tables to source cells via `expr` (`Assump["tax_rate", "val"]`, `IS["ebitda", @col]`) instead of repeating assumptions or copying values across tables and sheets.
- Explicit constants over inline literals: Keep inline numeric literals in `expr` to dimensionless math (`0`, `1`, `2`, unary `-1`, `-2`) and discrete function arguments (`ROUND*` digits, `YEARFRAC` basis, TVM `type`/`guess`, lookup modes, `INDEX` positions, `DATE` components, `PERCENTILE.INC` `k`). Define unit conversions, scale shifts, calendar conventions (`kg/lb`, `10000`, `365`), and assumptions upfront in labeled input or constant cells and reference them via `Table["row", "col"]` so units, direction, and precision stay auditable (other inline numeric literals trigger `FORMULA_HARDCODED_LITERAL` in `compiled.check()`).
- Grid decomposition: Because `f8` lowers `expr` verbatim without re-rolling, range functions (`SUM`, `SUMPRODUCT`, `NPV`) emit Excel ranges (`SUM(C5:G5)`) while expanded sums lower term-by-term. Put intermediate steps in helper rows, columns, or tables instead of host string interpolation or unrolled scalar chains.
- Formula auditing: Numeric checks pass even on hardcoded or bloated cells. Run `compiled.check()` and spot-check `compiled.summary()` (`totalMeasureInputs` vs. `totalFormulaCells`) alongside `compiled.table(id).toMarkdown("formulas")` on key tables.

## Core Contracts & Excel Divergences

- 2D coordinates: Use bare table ID or `@table` with double-quoted keys (`Table["row", @col]`, `@table["row", col.prev]`, `Table["r1".."r2", @col]`). No dot access, unquoted keys, or slices across gutters, section headers, or horizontal `descriptor` columns (`references/syntax-and-grid.md`).
- Strict grammar: Uppercase functions (`SUM`, `XLOOKUP`, `STDEV.S`, `NORM.S.DIST`) and booleans (`TRUE`, `FALSE`); no unary `+`, `&`, `==`, `!=`, malformed dotted function names, or unparenthesized chained comparisons (`a = b = c`). Use `_` only for intermediate omitted optionals (`PMT(r, n, pv, _, 1)`), never trailing.
- Strict DAG, typing & empties: Zero circular references (use closed-form algebra). No implicit coercions between `Number`, `Text`, `Boolean`, and `null`. Formulas reject empty cells except sparse `start..end` slices in math/statistical/logical aggregations and unselected lookup slice elements (`NPV`/`IRR`/`XNPV`/`XIRR` require explicit `0.0`); numeric/statistical/financial aggregations reject `descriptor` columns (`references/functions.md`).
- Monomorphic branches & omitted functions: 3-arg `IF(cond, t, f)` with `Boolean` condition; branch arms (`IF`, `CHOOSE`, `IFERROR`, `XLOOKUP`) must share one scalar type (`NA()` unifies with any type). Volatile/spill functions and `ISBLANK`, `COUNTA`, `IFS`, `SWITCH`, `IFNA`, `ISNA`, `DAYS`, `*IFS` (`SUMIFS`..`MAXIFS`), `IPMT`, `PPMT`, `CUMIPMT`, `CUMPRINC`, `EFFECT`, `NOMINAL` are omitted (`references/functions.md` has composition patterns).
- Dates & lookups: `DATE(yyyy, m, d)` requires 4-digit years (`1900..=9999`) with no rollover (use `EDATE`/`EOMONTH`); `XLOOKUP`/`XMATCH` omit wildcard `match_mode = 2`.
- Reference lowering: Dynamic selectors (`@col`, `@row`, `prev`, `next`) work in 0D overrides as well as 1D rules and emit relative Excel references; static `Table["r", "c"]` emits `$B$5` (`references/syntax-and-grid.md`).
- Format scaling: `"percentage"` scales stored decimals by `100x` (`0.05` -> `"5.0%"`), whereas `"basis_points"` is unscaled to match Excel (`55` -> `"55 bps"`; storing `0.0055` renders `"0 bps"` and triggers `BASIS_POINTS_ROUNDED_ZERO` in `compiled.check()`).

## Reference Index

Read on demand — do not load all files up front:

- `references/syntax-and-grid.md`: 2D coordinate grammar, `Model`/`Sheet`/`Table`/`Cell` builders, `addColumn`/`addRow`/`setCell`/`setCells`, and 3-tier specificity lattice.
- `references/layout-and-styling.md`: Section headers/gutters, `BandInput`/`LaneInput`/`setBands`, `auto`/`grid` modes, `SheetPrintSpecInput`/`HeaderFooterInput`, format presets, styles, shades, currencies, themes, and conditional formatting (`cf`).
- `references/functions.md`: 45 built-in functions, type/empty/`_` omission rules, omitted-function composition patterns, lookup modes, `YEARFRAC` bases, and runtime errors.
- `references/auditing-and-repair.md`: `CompiledModel`, `RecomputedModel`, and `TableAuditor` APIs, Markdown/dict exports, `f8-engine` types, and `F8Error` hierarchy.
