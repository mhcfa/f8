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
4. Diagnose failures: Catch `F8Error` directly for Pass 4/6a formula, evaluation, conditional-format-type, lowering, WASM sync init, and disposed-handle errors (browser `await init()` rejections propagate unwrapped), or catch specific subclasses (`CycleDetectedError`, `ReferenceResolutionError`, `FormulaParseError`, `SpecificationError`, `InspectionError`, `EmissionError`).
5. Inspect & sweep: Use `compiled.check()` for bounded triage (pass `{ inputTables: [...] }` to detect unused inputs) and follow `nextAction` via `compiled.diagnostics(...)`, `compiled.toMarkdown("layout", ...)`, or `compiled.unreferencedInputs(...)`.
   - Use `compiled.toMarkdown("values" | "index")` for whole-workbook overviews; drill in via `compiled.errors()`, `compiled.table(id)` (`TableAuditor`), `compiled.num(...)`, `compiled.inspectCell(...)`, or `compiled.precedentsOf(...)` / `dependentsOf(...)`.
   - Run sensitivity sweeps via `compiled.recompute(overrides)` (`RecomputedModel`).
   - Default emission (`strict: false`) writes runtime error cells into `.xlsx` (or literal text strings under `valuesOnly`); `{ strict: true }` blocks emission (`EmissionError`) only when `compiled.hasErrors()` is `true`, while `compiled.check()` warnings are non-blocking diagnostics you can optionally review before emitting.
6. Emit & dispose (optional): Write `.xlsx` via `compiled.save(path, options)` or bytes (`Uint8Array`) via `compiled.emitWorkbook(options)` (pass `{ strict: true }` to block emission on runtime errors); free WASM memory on `CompiledModel` and `RecomputedModel` handles via `dispose()` or `using`.

CLI (`f8` or `npx f8`):

- `f8 guide [syntax|layout|functions|audit|all|--all|--list]`: Stream reference docs to stdout.
- `f8 agent init [--dest DIR] [-f|--force]`: Scaffold `.agents/skills/f8-modeling` into workspace.
- `f8 theme init [-f|--force]`: Write default `corporate_navy` theme to `theme.json`.

## Authoring Principles

- Express derived metrics, totals, and linked values as `expr` formulas rather than computing or repeating literals in TypeScript: literal `measure` cells style as `input_text`, count as `measureInputs`, trigger the non-blocking `VECTOR_LITERAL_OVERRIDE` warning between inherited vector-formula cells, and create no DAG edges (so `recompute()` pins and live Excel edits do not propagate to repeated copies, and unlinked source cells in `inputTables` trigger opt-in `UNREFERENCED_INPUT` warnings).
- Compilation permits any finite numeric literal in `expr`, while literals outside `{0, 1, 2, -1, -2}` (and `-0.0`) outside exempt discrete API slots (`ROUND*` digits, `YEARFRAC` basis, `DATE` components; full list in `references/auditing-and-repair.md`) emit the non-blocking `FORMULA_HARDCODED_LITERAL` warning; moving constants or assumptions into labeled input cells referenced via `Table["row", "col"]` clears the warning and enables `recompute()` overrides.
- Avoid interpolating computed numbers into `expr` (drops DAG dependencies and triggers the non-blocking `FORMULA_HARDCODED_LITERAL` warning for non-exempt literals), and split large unrolled chains into helper rows, columns, or range slices (`SUM`, `SUMPRODUCT`, `NPV` emit Excel ranges like `SUM(C5:G5)` rather than term-by-term formulas) to stay within the non-blocking `FORMULA_COMPLEXITY` warning (`> 20` AST refs or `> 500` lowered UTF-16 code units) and hard `F8Error` limits (`64` nesting, `255` args, `8,192` UTF-16).

## Core Contracts & Excel Divergences

- Address cells in 2D brackets with bare table ID or `@table` and double-quoted keys (`Table["row", @col]`, `@table["row", col.prev]`, `Table["r1".."r2", @col]`); dot access or unquoted keys throw `FormulaParseError`, and slices across gutters, section headers, or horizontal `descriptor` columns throw `ReferenceResolutionError` (`references/syntax-and-grid.md`).
- Write uppercase functions (`SUM`, `XLOOKUP`, `STDEV.S`) and booleans (`TRUE`, `FALSE`); lowercase names, unary `+`, `&`, `==`, `!=`, malformed dotted names, and unparenthesized chained comparisons (`a = b = c`) throw `FormulaParseError`.
- Use `_` only for intermediate omitted optionals (`PMT(r, n, pv, _, 1)`); omit trailing optionals directly (passing `_` for required or trailing optional arguments throws `F8Error`).
- Circular dependencies throw `CycleDetectedError` (use closed-form algebra), and cross-type or empty operands between `Number`, `Text`, `Boolean`, and `null` have no implicit coercion and throw `F8Error`.
- Guard against empty cells in formulas: only sparse `start..end` slices in math/statistical/logical aggregations and unselected lookup slice elements accept empty cells (`NPV`/`IRR`/`XNPV`/`XIRR` require explicit `0.0`), and numeric/statistical/financial aggregations reject `descriptor` columns (`references/functions.md`).
- Use 3-arg `IF(cond, t, f)` with a `Boolean` condition and unify branch arms (`IF`, `CHOOSE`, `IFERROR`, `XLOOKUP`) to one scalar type (`NA()` unifies with any type).
- Omitted Excel functions throw `F8Error`: volatile/spill functions and `ISBLANK`, `IFS`, `SWITCH`, `IFNA`, `ISNA` are excluded (use `IF`, `CHOOSE`, `IFERROR`, `ISERROR`, and explicit non-empty modeling); `COUNTA`, `*IFS` (`SUMIFS`..`MAXIFS`), `IPMT`..`NOMINAL`, `DAYS`, and legacy/algebraic stat wrappers are also omitted with composition patterns in `references/functions.md`.
- `DATE(yyyy, m, d)` evaluates to runtime `#NUM!` for years outside `1900..=9999` or month/day rollovers (use `EDATE`/`EOMONTH`), and `XLOOKUP`/`XMATCH` wildcard `match_mode = 2` evaluates to runtime `#VALUE!`.
- Expect dynamic selectors (`@col`, `@row`, `prev`, `next`) to lower to relative Excel refs in both 0D overrides and 1D rules, while static `Table["r", "c"]` lowers to `$B$5` (`references/syntax-and-grid.md`).
- Store `"percentage"` values as decimals scaled `100x` (`0.05` -> `"5.0%"`), and store `"basis_points"` values unscaled to match Excel (`55` -> `"55 bps"`; storing `0.0055` renders `"0 bps"` and triggers `BASIS_POINTS_ROUNDED_ZERO`).

## Reference Index

Load only the reference needed for the current task:

- `references/syntax-and-grid.md`: 2D coordinate grammar, `Model`/`Sheet`/`Table`/`Cell` builders, `addColumn`/`addRow`/`setCell`/`setCells`, strict input validation, and 3-tier specificity lattice.
- `references/layout-and-styling.md`: Section headers/gutters, `BandInput`/`LaneInput`/`setBands`, `auto`/`grid` modes, `SheetPrintSpecInput`/`HeaderFooterInput`, format presets, styles, shades, currencies, themes, and conditional formatting (`cf`).
- `references/functions.md`: 45 built-in functions, type/empty/`_` omission rules, `_xlfn.` lowering, omitted-function composition patterns, lookup modes, `YEARFRAC` bases, and runtime errors.
- `references/auditing-and-repair.md`: `CompiledModel`, `RecomputedModel`, `CheckReport`, all 16 `DiagnosticCode`s, `unreferencedInputs`, `EmissionOptions`, `TableAuditor`, Markdown/object exports, `f8-engine` types, and `F8Error` hierarchy.
