# Architecture Overview

Deterministic financial model compiler treating spreadsheets as compiled binary artifacts.

Scope: module boundaries, pass contracts, and cross-cutting invariants. Function catalogs, DSL syntax details, error variants, and layout/formatting micro-rules live in code/tests and bundled `f8-modeling` skills (`python/f8/skills/f8-modeling/`, `ts/skills/f8-modeling/`).

## 1. Core Philosophy & Architectural Invariants

- Code as single source of truth: Declarative Python and TypeScript SDKs compile into live, auditable `.xlsx` workbooks; spreadsheets are build artifacts, not source files.
- Explicit canonical IR: Exactly one representation per concept in `crates/f8-core`; zero implicit fallbacks, hidden defaults, or syntactic sugar. Ergonomic scaffolding is isolated to outer SDKs (`python/f8/`, `ts/`).
- Pure in-memory core: `crates/f8-core` and `crates/f8-wasm` perform zero filesystem I/O and emit `.xlsx` as in-memory byte buffers; disk persistence (`save()`) lives exclusively in outer language bindings (`crates/f8-python`, `python/f8/`, `ts/`).
- Orthogonal 2D matrix paradigm: Tables are general `R x C` matrices addressed by semantic coordinates `Table[row, col]`, agnostic to financial domain semantics (3-statement, LBO, cap table, waterfall share identical IR primitives).
- Strict input grammar & typing, exact Excel parity: Compile-time grammar, static type/shape/role checking, and runtime `Empty` guards fail fast with structured `F8Error`s (decoupled from Tier-2 `FormatPreset`), rejecting permissive Excel/Lotus syntax and weak-typing coercions. Numeric, date, TVM, statistical, and lookup value-domain failures evaluate to runtime `CellValue::Error(ExcelError)` values. Every accepted construct matches live Excel calculation semantics (IEEE-754 `-0.0` normalization, finite `#NUM!` overflow guards, case-insensitive ASCII text comparison, operator precedence, error bubbling, and 1900 leap-day reproduction).
- Pure static DAG: Excludes volatile functions (`NOW`, `TODAY`, `RAND`, `OFFSET`, `INDIRECT`) and runtime dynamic array spilling (`FILTER`, `SORT`, `UNIQUE`, `#`) to guarantee static layout planning and cell-level DAG resolution. Zero circular dependencies (FAST Standard Section 2.01); Tarjan SCC halts compilation with a semantic cycle trace, and simultaneous equations require closed-form formulations.
- Bit-for-bit determinism: Identical JSON specifications produce identical evaluated grids, cell formats, and `.xlsx` byte buffers (`IndexMap`/`IndexSet` wherever iteration or serialization order matters).

## 2. Compilation & Evaluation Pipeline

6-pass sequential pipeline:

```text
Pass 1: Ingest & Parse       (crates/f8-core/src/model/)
  │
Pass 2: IR Grid Expansion    (crates/f8-core/src/compiler/ir/)
  │
Pass 3: Dependency DAG & SCC (crates/f8-core/src/compiler/graph/)
  │
Pass 4: Topological Eval     (crates/f8-core/src/compiler/eval/)
  │
Pass 5: Spatial Layout       (crates/f8-core/src/compiler/layout/)
  │
Pass 6: Lowering & Emission  (crates/f8-core/src/compiler/lowering/, crates/f8-core/src/compiler/emission/)
```

### Pass Contracts

1. Ingest & Parse (`f8_core::model`):
   - Deserializes JSON specifications into typed schema structs (`ProjectManifest`, `SheetSpec`, `BandSpec`, `LaneSpec`, `TableSpec`, `Theme`) with `#[serde(deny_unknown_fields)]` on strict input structures.
   - Validates structural schema invariants at ingest: valid Excel sheet names (rejecting control characters, `"`, and uppercase future-function call tokens from `model::xlfn`) and grid bounds, band/lane/table hierarchy, globally unique `TableId` placement, and single-lane-only `collapsible: true` tables (rejected when `band.lanes.len() > 1`), non-empty tables (`>= 1` `Data` column and `>= 1` `Data` row), static table string (`<= 32,767` UTF-16) and audit note (`<= 32,713` UTF-16) bounds, sheet layout mode (`auto` | `grid`), opt-in print and header/footer constraints, table-level conditional formatting schemas (`Measure`-only targets, anchor slot/ordering bounds, 255 UTF-16 text-threshold limit, and complete `CellCompare` rule-shadowing rejection across real intervals, Unicode case-insensitive text, style channels, and `stop_if_true`), formatting/color/Excel-safe theme metric and typography bounds (column widths `0.5..=255.0`, font sizes `1.0..=409.0`, non-empty control-char-free `font_family <= 31` UTF-16, strict hex `Theme.conditional_formats` tokens), and finite numeric literals.
2. IR Grid Expansion & Formula Parsing (`f8_core::compiler::ir`, `f8_core::expr`):
   - Registers sheet/table metadata (`SymbolTable`) and expands `CellGrid` in canonical `sheet -> band -> lane -> table` order into discrete `CellId { table, row, col }` nodes.
   - Parses formula strings via a custom lexer and Pratt parser into round-trippable `Expr` AST nodes, enforcing explicit grammar (uppercase single or dotted function names, positive integer `prev`/`next` offsets, positional `_` omission confined to `CallArg`, no unary `+` or unparenthesized chained comparisons).
   - Enforces the 3-tier specificity lattice (`0D Cell Override` > `1D Row Rule` XOR `1D Column Rule` > `Explicit Null / Error`): conflicting row/column expressions, shades, or currencies and unassigned calculable cells fail compilation; vector formulas never broadcast into `descriptor` columns.
   - Resolves cell formatting, notes, shades (`shade: "none"` clears inheritance), and currency (`Point > Vector > table.currency > usd`).
3. Dependency DAG & SCC (`f8_core::compiler::graph`):
   - Resolves cell and range selectors (`Table[row, col]`, `@table`, `@row`, `@col`, `prev(k)`/`next(k)`, and `start..end` slices) into concrete `CellId`s and `ResolvedSlice`s carrying `AxisRole` (`Measure` | `Descriptor`) while remaining function-agnostic.
   - Enforces physical contiguity across range slices (rejecting intervening gutters, section headers, or `Descriptor` columns inside horizontal ranges) for 1:1 A1 rectangle mapping in Pass 6a; row and column offsets skip structural dividers and descriptor columns.
   - Computes deterministic evaluation order and `topo_rank` via Kahn's algorithm with declaration-order tie-breaking; cycles fail fast via Tarjan SCC (`GraphError::CircularDependency`). Exposes `O(|dirty| log |dirty|)` forward `dirty_dependents` extraction stopping at pinned barriers for incremental recomputation.
4. Topological Evaluation (`f8_core::compiler::eval`, `f8_core::functions`, `f8_core::value`):
   - Stage A (static validation): Single bottom-up topological pass via `FunctionRegistry` synthesizing persisted `Option<ValueType>` per cell (retained on `EvaluatedModel` even when runtime evaluation produces `ExcelError`). Enforces arity (capped at `<= 255` arguments), intermediate-only `_` omission, Excel AST physical limits (function-call nesting depth `<= 64`, formula string literals `<= 255` UTF-16), static operand/comparison/argument types, `AxisRole` policies (`MeasureOnly`), direct duplicate cell-reference rejection (`ValidationPolicy::UniqueCellAggregation` on `SUM`, `AVERAGE`, `COUNT`, `MEDIAN`, `STDEV.S`), monomorphic branch/lookup return unification, homogeneous lookup/`INDEX` slices, range-slot references, and slice rank/dimension compatibility across both active and dormant branches without inspecting literal values.
   - Stage B (active evaluation): Evaluates cells in topological order over zero-clone `ValueLookup<'a>` (`Full | Overlay`) with lazy short-circuiting on branching/lookup functions (`IF`, `IFERROR`, `CHOOSE`, `XLOOKUP`). Fails compilation on disallowed `CellValue::Empty` values (operands, scalar/`1x1` arguments, `EmptyPolicy::Forbid` slots, taken branch/lookup outputs, and root formula results) and defensively guards root formula `CellValue::Text` outputs against `> 32,767` UTF-16 (`EvaluatedStringTooLong`); unselected `Empty` cells are tolerated only inside syntactic slices on `EmptyPolicy::AllowInSlice` parameters.
   - Runtime domain errors: Value-domain violations (division by zero, out-of-range dates/indices, invalid mode codes, non-convergent solvers, overflow) evaluate to `CellValue::Error(ExcelError)` without aborting compilation; downstream formulas propagate them or trap them via `IFERROR` / `ISERROR`.
   - Post-Pass-4 conditional format validation: Pure `validate_conditional_formats` checks `TableSpec.conditional_formats` in canonical `sheet -> band -> lane -> table` order against persisted Stage A `cell_types()` and `CellGrid`, rejecting `ValueLiteral::Null` cells and target/threshold static type mismatches on `CellCompare` (tolerating error-only formulas such as `NA()`) and non-numeric targets on color scales before Pass 5/6.
5. Spatial Layout Planning (`f8_core::compiler::layout`):
   - Plans 0-indexed physical worksheet coordinates (`LayoutMap`) reserving Row `0` / Col `0` as blank sheet margins. Band/lane/table stacking guarantees structural non-overlap while enforcing Excel grid bounds.
   - Computes 1:1 physical column spans (`TablePlacement.col_spans`), aligned title banner extents (`title_end_col`), UAX #11 display-width column sizing (`display_width`), vertical table anatomy (title, subtitles, multi-tier headers, body), and opt-in print areas and manual row breaks (`SheetLayout.print`).
   - Supports two sheet layout modes: `auto` (clamped per-column widths with multi-line `wrap_text`) and `grid` (uniform sheet column width `W`, closed-form multi-column `descriptor` overflow spans aligned across leading descriptor prefixes per lane, `wrap_text = false`, single-line cells/headers).
6. Formula Lowering & Emission (`f8_core::compiler::lowering`, `f8_core::compiler::emission`):
   - Pass 6a (Lowering): Catalog-agnostic AST-to-Excel `=` emitter mapping dynamic selectors to relative A1 refs, static keys to `$`-pinned absolute refs, slices to per-endpoint pinned rectangles, cross-sheet refs to `'Sheet'!Addr`, intermediate omitted args to empty positional slots, and finite floats to lossless Excel literals, while rejecting formulas whose emitted UTF-16 length (including leading `=` plus shared `model::xlfn` `_xlfn.`/`_xlfn._xlws.` prefix overhead) exceeds `8,192` (`LoweringError::FormulaTooLong`) without mutating clean `LoweredFormulaMap` display strings.
   - Pass 6b (Emission): Crate-private `WorkbookEmitter` (invoked solely through `CompiledModel::emit_workbook` and `Compiler::emit_workbook` so `EmissionOptions::strict` cannot be bypassed) writes in-memory `.xlsx` buffers via `rust_xlsxwriter` (Excel 2023 Office theme, `zmij` numeric serialization, AST-driven `_xlfn.`/`_xlfn._xlws.` OpenXML formula emission from shared `model::xlfn` tables so string literals stay intact, OpenXML `quotePrefix` protection on formula-like text literals, and pre-populated formula `<v>` value caches or `<v>0</v>` placeholders when `omit_formula_cache` is enabled).
   - Style & presentation emission: Deduplicates OpenXML styles via `FormatCache`, enforces input/formula/descriptor text color precedence, aligns super-headers via `CenterAcross` (zero merged cells), emits styled blank runways with span-edge border gating for spanned `grid` descriptors, writes opt-in row outline grouping (`collapsible`) and worksheet print/header-footer OpenXML, and emits Layer 2 table-level conditional formatting (`cellIs` `<dxf>` channel deltas via `ToneStyleMode`, 2-/3-color `<colorScale>` stops, minimal sorted physical Cartesian A1 `sqref` rectangles via `set_multi_range`, `format_number_literal` numeric serialization, and explicit Excel string quoting; preserved under `values_only`).

### Inspection, Diagnostics & Incremental Recompute Facade (`f8_core::compiler::compiled`)

- `CompiledModel`: Immutable in-memory artifact consolidating all pass outputs (`manifest`, `tables`, `theme`, `symbol_table`, `grid`, `graph`, `evaluated`, `layout_map`, `lowered_map`) plus an optional snapshotted custom `FunctionRegistry` (`None` resolving to `FunctionRegistry::standard_ref()`, excluded from `PartialEq`) for inspection, diagnostics, recomputation, and emission without re-running passes:
  - Diagnostics & workbook output: On-demand diagnostic engine (`diagnostics/`: `mod.rs`, `error_trace.rs`, `layout.rs`, `formula.rs`) backed by shared Pass 5 `auto`/`grid` width, geometry, and print helpers (`layout_metrics.rs`) and threaded with the model's retained `&FunctionRegistry` exposes bounded `check(options)` (`CheckReport` with `to_markdown(ActionSyntax)`), filtered `diagnostics(filter)`, fast-path `has_errors()`, opt-in `unreferenced_inputs(sheets, tables)`, root-first `errors()` with exact AST error-origin tracing (`origin`, `root_causes`, explicit `NA()` warning/escalation), static layout/AST/spec and value-format checks (`AUTO_MIXED_COLUMN_ROLES`, `STACKED_COLUMN_MISALIGNMENT`, `SUBTOTAL_DOUBLE_COUNT`, `IFERROR_ZERO_IN_DISTRIBUTION`, `DEAD_VECTOR_EXPR`, `FORMULA_COMPLEXITY`, `VECTOR_LITERAL_OVERRIDE`, `FORMULA_HARDCODED_LITERAL`, `BASIS_POINTS_ROUNDED_ZERO`), disjoint `summary()` counts (`measure_inputs`, `formula_cells`, `descriptor_cells`, `empty_cells`) + diagnostic rollups, `to_markdown(options)` (`values`, `index`, and `layout` with shared `## Diagnostics`), and `emit_workbook(options)` (enforcing `has_errors()` when `EmissionOptions.strict` is `true`).
  - Coordinate & structure queries: `parse_coordinate`, `cell_value`, `cell_formatted`, `inspect_cell`, `inspect_table` (including cell and section-header `note`), `inspect_sheet`, and `precedents_of` / `dependents_of` (`DependencyTraceOptions`: `recursive`, `max_depth`, `tree | flat`, full-DAG `transitive_count`, `DependencyTruncation`, `formula_expr`).
- `RecomputedModel`: Immutable value-only overlay (`Arc<CompiledModel>` + pinned `NodeIndex` set + `values`/`cell_types` delta overlays + its own optional snapshotted `FunctionRegistry`, where `None` always resolves to `FunctionRegistry::standard_ref()` with no fallback to base) created via `CompiledModel::recompute` (defaulting to `self.registry()`) / `recompute_with_registry` without mutating the base model or re-running Pass 5/6a. Enforces finite numbers and `<= 32,767` UTF-16 strings on overrides and recomputed formula text; skips Stage A when override static types match; otherwise runs incremental dirty-subgraph Stage A validation before Stage B re-evaluation, supporting chained recomputes and shared read/diagnostic APIs (`cell_value`, `cell_formatted`, `errors`, `check`, `diagnostics`, `has_errors`, `parse_coordinate`).

## 3. Structural Hierarchy

- Workbook: Root manifest defining global model metadata, themes, and sheet ordering.
- Sheets: Worksheet containers managing tab color, freeze panes, gridlines, layout mode (`auto` | `grid`), opt-in print settings (`SheetPrintSpec`), and 2D band/lane table arrangement (`SheetSpec.bands -> BandSpec.lanes -> LaneSpec.tables`).
- Tables: Named 2D matrices indexed by `[RowId, ColId]` with globally unique IDs across the workbook.
- Cells: Discrete calculation nodes uniquely addressed by `CellId { table, row, col }`.

## 4. 3-Tier Separation of Concerns

Strict decoupling of semantic identity, visual presentation, and physical grid location:

| Tier                   | Table Axis                  | Row Axis                                 | Column Axis                    | Responsibility                             | Mutability                                 |
| :--------------------- | :-------------------------- | :--------------------------------------- | :----------------------------- | :----------------------------------------- | :----------------------------------------- |
| **1. Identity (`id`)** | `id: "IncomeStatement"`     | `id: "revenue"`                          | `id: "2024E"`                  | Logic, formulas, AST, DAG                  | Immutable programmatic ID                  |
| **2. Presentation**    | `title: "Income Statement"` | Descriptor cell (`line_item: "Revenue"`) | `headers: ["2024 (Forecast)"]` | Visual display labels                      | Editable without breaking formulas         |
| **3. Physical Grid**   | Sheet bands & lanes         | Row index                                | Column index                   | Concrete Excel coordinates (`C10`, `$B$4`) | Deterministically planned by layout engine |

### Layering: Core Compiler vs. Language Adapters

- Core compiler (`crates/f8-core`):
  - Pure in-memory 6-pass compiler, IR, function catalog, and `.xlsx` byte emitter; zero filesystem I/O; domain-agnostic; strictly unidirectional top-level module layering (`model -> expr -> value -> functions -> compiler`) with centralized precision validation in `value::format`.
- Python bindings & SDK (`crates/f8-python`, `python/f8/`):
  - Leaf native PyO3 extension (`abi3-py312`, zero upward imports into `python/f8/`) exposing internal `_CompiledModel` and `_RecomputedModel` handles over shared `Arc<CompiledModel>`, releasing the GIL (`py.allow_threads`) on compilation, emission, recompute, diagnostics (including pre-rendered `CheckReport` Markdown), and workbook scans, and mapping core diagnostics onto a structured `F8Error` hierarchy.
  - Immutable `python/f8/model.py` wrappers (`CompiledModel`, `RecomputedModel`, `compile`, `ModelView`), fluent builder DSL (`Model`, `Sheet`, `Band`, `Lane`, `Table`, `Cell`, `PrintSetup`, `HeaderFooter` with workbook-to-sheet print cascade, and `cf` conditional-formatting helpers), factory-only `CheckReport` (pre-rendered Markdown, zero FFI round-trip) and `TableAuditor` (`to_dict`, `to_markdown`, Jupyter `_repr_markdown_`), filesystem `save()`, CLI (`f8 guide`, `f8 agent init`, `f8 theme init`), and bundled `f8-modeling` skill (`python/f8/skills/f8-modeling/`).
- WebAssembly bindings & TypeScript SDK (`crates/f8-wasm`, `ts/`):
  - `wasm32-unknown-unknown` bindings via `wasm-bindgen` and JSON serialization (`serde_json`) with zero filesystem I/O, structured `F8Error` payloads, pre-rendered `CheckReport` Markdown inside `check()`, and independent `dispose()` / `[Symbol.dispose]()` lifecycles over shared `Arc<CompiledModel>`.
  - Synchronous WASM initialization in server/CLI runtimes (Node.js, Bun, Deno) and async `init()` for browsers; `camelCase` `CompiledModel`/`RecomputedModel` sharing `ModelView` (`check`, `diagnostics`, `hasErrors`, `errors`, `value`, `num`, `formatted`, `recompute`), fluent builder DSL (`cf` conditional-formatting helpers), factory-only `CheckReport` (zero Markdown FFI round-trip), `TableAuditor`, `node:fs` `save()`, CLI, and bundled `f8-modeling` skill (`ts/skills/f8-modeling/`).

## 5. Technology Stack

| Component             | Technology                                | Purpose                                                                      |
| :-------------------- | :---------------------------------------- | :--------------------------------------------------------------------------- |
| **Serialization**     | `serde`, `serde_json`                     | Type-safe JSON specification parsing and validation                          |
| **Formula parser**    | Custom lexer & Pratt parser               | Formula expression tokenization and AST parsing                              |
| **Graph engine**      | `petgraph`                                | Directed dependency graph, Tarjan SCC cycle detection, Kahn topological sort |
| **Evaluation engine** | Native Rust                               | Topological evaluation with Excel parity and lazy branch dispatch            |
| **Function catalog**  | Extensible trait registry                 | Built-in Excel function implementations                                      |
| **Workbook emitter**  | `rust_xlsxwriter`                         | Native OpenXML `.xlsx` generation with live formulas and deduplicated styles |
| **Python bridge**     | `pyo3`, `maturin`, `pythonize`            | Native C-extension (`abi3-py312`), GIL release, exception mapping            |
| **Python SDK**        | Python 3.12+ (`uv`)                       | Fluent builder DSL, table auditor, CLI, bundled agent skills                 |
| **WASM bridge**       | `wasm-bindgen`, `serde_json`              | Universal `wasm32-unknown-unknown` compiler and inspection bindings          |
| **TypeScript SDK**    | TypeScript 7 (`pnpm`, `oxlint`, `vitest`) | Fluent builder DSL, table auditor, CLI, bundled agent skills                 |

## 6. Workspace Architecture

Cargo workspace separating the core compiler from Python native bindings, WebAssembly bindings, and distribution packages:

```text
f8/
├── Cargo.toml                  # Workspace root: shared dependencies and lints
├── package.json                # Root TypeScript package manifest (f8-engine)
├── pyproject.toml              # Root Python package manifest (f8-engine)
├── crates/
│   ├── f8-core/                # Pure in-memory calculation compiler & IR
│   │   └── src/
│   │       ├── model/          # Specification schemas & ingest validation
│   │       ├── expr/           # Expression AST & Pratt parser
│   │       ├── value/          # Runtime values (CellValue, ExcelError) & parity rules
│   │       ├── functions/      # Function registry, traits, & catalog
│   │       └── compiler/       # 6 sequential compiler passes & CompiledModel facade
│   │
│   ├── f8-python/              # Leaf native PyO3 C-extension bindings (abi3-py312)
│   │   └── src/                # Compiler bridge, _CompiledModel/_RecomputedModel handles, strict Serde marshaling, & error mapping
│   │
│   └── f8-wasm/                # WebAssembly bindings (wasm32-unknown-unknown)
│       └── src/                # WasmCompiledModel, JSON Serde bridge, & WasmErrorPayload
│
├── python/                     # Python SDK package
│   └── f8/                     # CompiledModel/RecomputedModel wrappers (model.py), fluent builder, TableAuditor, CLI, & bundled skills
│
├── ts/                         # TypeScript SDK package
│   ├── src/                    # Fluent builder, TableAuditor, CLI, CompiledModel, & F8Error hierarchy
│   ├── skills/                 # Bundled TypeScript f8-modeling agent skill
│   └── tests/                  # Vitest integration test suite
│
└── docs/                       # Architecture overview & active task specs
    ├── architecture.md         # Compiler pipeline, invariants, & module boundaries
    └── specs/drafts/           # Ephemeral task specifications
```
