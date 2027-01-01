# Architecture Overview

Deterministic financial model compiler treating `.xlsx` workbooks as compiled binary artifacts generated from declarative Python and TypeScript specifications.

## How f8 Works

- Source of truth: Declarative Python and TypeScript SDKs compile to live, auditable `.xlsx` workbooks; spreadsheets are build artifacts, not editable source files.
- Structural hierarchy: Workbooks contain sheets arranged as 2D `bands -> lanes -> tables`, where each table is a domain-agnostic `R x C` matrix with a globally unique `TableId` and discrete `CellId { table, row, col }` nodes.
- 3-tier separation: Semantic identity (`id` used by formulas, AST, and DAG), presentation labels (titles, headers, descriptor cells), and physical Excel coordinates (planned by layout) are strictly decoupled.
- Reference surface: Function catalogs, DSL syntax details, error variants, and modeling micro-rules live in code, tests, `README.md`, and bundled `f8-modeling` skills (`python/f8/skills/f8-modeling/`, `ts/skills/f8-modeling/`).

## Module & Layer Boundaries

- Core compiler (`crates/f8-core`): Pure in-memory, domain-agnostic 6-pass compiler, canonical IR, function registry, and `.xlsx` byte emitter with strictly unidirectional top-level layering (`model -> expr -> value -> functions -> compiler`).
- I/O boundary: `crates/f8-core` and `crates/f8-wasm` perform zero filesystem I/O and emit `.xlsx` as in-memory byte buffers; disk `save()` lives exclusively in outer language adapters (`crates/f8-python`, `python/f8/`, `ts/`).
- Python bindings & SDK (`crates/f8-python`, `python/f8/`): Leaf native PyO3 extension (`abi3-py312`, zero upward imports into `python/f8/`) wrapping shared `Arc<CompiledModel>` handles; ergonomic builders, immutable model wrappers, auditing, CLI, and bundled skills live in `python/f8/`.
- WASM bindings & TypeScript SDK (`crates/f8-wasm`, `ts/`): `wasm32-unknown-unknown` JSON Serde bridge over shared `Arc<CompiledModel>` with independent `dispose()` / `[Symbol.dispose]()` lifecycles; `ts/` adds synchronous server/CLI init, async browser `init()`, ergonomic builders, auditing, CLI, and bundled skills.
- Cross-SDK parity: Python (`crates/f8-python`, `python/f8/`) and TypeScript/WASM (`crates/f8-wasm`, `ts/`) APIs and FFI marshaling stay synchronized; `CheckReport` Markdown is pre-rendered in Rust without FFI round-trips.
- Error boundary: Compiler, evaluation, inspection, and emission bridge errors across Python and TypeScript/WASM inherit from structured `F8Error`; ergonomic builders, `cf` helpers, Python `TableAuditor`, and frozen wrappers may raise native language errors (`ValueError`, `KeyError`, `AttributeError`, `TypeError`, `Error`).

## Compilation Pipeline & Artifacts

Six sequential passes inside `crates/f8-core`:

1. Ingest & parse (`crates/f8-core/src/model/`): Deserializes JSON specs with `deny_unknown_fields` and validates structural hierarchy, conditional-format schemas, and Excel-safe bounds upfront.
2. IR expansion & formula parsing (`crates/f8-core/src/compiler/ir/`, `crates/f8-core/src/expr/`): Expands `CellGrid` in canonical `sheet -> band -> lane -> table` order, parses explicit formula ASTs, and enforces the 3-tier specificity lattice (`0D cell` > `1D row` XOR `1D col`, rejecting conflicting row/col rules and preventing vector formulas from broadcasting into `descriptor` columns).
3. Dependency DAG & SCC (`crates/f8-core/src/compiler/graph/`): Resolves selectors function-agnostically into `CellId`s and range slices, enforces physical contiguity across slices for 1:1 A1 rectangle mapping, orders nodes deterministically via Kahn's algorithm, rejects cycles via Tarjan SCC, and extracts forward dirty dependents stopping at pinned barriers.
4. Two-stage topological evaluation (`crates/f8-core/src/compiler/eval/`, `crates/f8-core/src/functions/`, `crates/f8-core/src/value/`): Stage A statically validates types, roles, shapes, and arity across both active and dormant branches, persists static `ValueType`s, and validates conditional formats against them; Stage B lazily evaluates cells in topological order over zero-clone overlays.
5. Spatial layout (`crates/f8-core/src/compiler/layout/`): Plans deterministic 0-indexed worksheet coordinates reserving Row `0` / Col `0` as blank margins, guaranteeing non-overlapping band/lane stacking in `auto` (wrapped per-column widths) and `grid` (uniform column width with multi-column descriptor overflow) modes.
6. Lowering & emission (`crates/f8-core/src/compiler/lowering/`, `crates/f8-core/src/compiler/emission/`): Pass 6a performs catalog-agnostic AST-to-A1 lowering without mutating display strings; Pass 6b writes in-memory `.xlsx` buffers with live formulas, value caches, deduplicated styles, conditional formatting, and AST-driven `_xlfn.` prefixing from shared `crates/f8-core/src/model/xlfn.rs` metadata.

Artifacts exposed by `crates/f8-core/src/compiler/compiled/`:

- `CompiledModel`: Immutable snapshot of all pass outputs plus an optional custom `FunctionRegistry` (`None` resolving to `FunctionRegistry::standard_ref()`) serving inspection, diagnostics, Markdown export, recomputation, and strict-gated emission without re-running passes.
- `RecomputedModel`: Immutable value-only overlay over `Arc<CompiledModel>` that skips layout and lowering, skips Stage A when override static types match, and resolves `None` strictly to `FunctionRegistry::standard_ref()` without falling back to the base model's registry.

## Domain Invariants

- Pure static DAG: Excludes volatile functions (`NOW`, `TODAY`, `RAND`, `OFFSET`, `INDIRECT`) and runtime dynamic array spilling (`FILTER`, `SORT`, `UNIQUE`, `#`) to guarantee static layout planning; zero circular dependencies are permitted.
- Compile-time strictness vs runtime errors: Grammar errors, static type/shape/role mismatches, and disallowed `CellValue::Empty` values fail compilation fast with `F8Error`, decoupled from presentation `FormatPreset`; numeric, date, TVM, statistical, and lookup domain violations evaluate to runtime `CellValue::Error(ExcelError)` values that propagate or trap via `IFERROR` / `ISERROR`.
- Exact Excel parity: Every accepted formula and lowered construct matches live Excel calculation semantics (IEEE-754 `-0.0` normalization, finite `#NUM!` overflow guards, case-insensitive ASCII text comparison, operator precedence, error bubbling, and 1900 leap-day reproduction).
- Bit-for-bit determinism: Identical JSON specifications produce identical evaluated grids, cell formats, and `.xlsx` byte buffers.
- Encapsulated strict emission: `WorkbookEmitter` stays crate-private behind `CompiledModel::emit_workbook` and `Compiler::emit_workbook` so `EmissionOptions::strict` error gating cannot be bypassed publicly.
- Zero merged cells: Multi-column super-headers align via `CenterAcross`, never OpenXML merged cells.

## Extra Verification & Sync Gates

- Excel parity coverage: Cover accepted formula and lowering constructs with Excel-verified tests in `crates/f8-core/tests/fixtures/parity_suite.rs` and unit/integration suites.
- WASM & TS skill bundling: Run `pnpm build` (rebuilding WASM and copying `ts/skills/` into `dist/skills/`) before TypeScript checks and `pnpm test` whenever Rust or `ts/skills/` changes.
- Bundled skill & README sync: Sync `python/f8/skills/f8-modeling/`, `ts/skills/f8-modeling/`, and `README.md` whenever user-facing DSL syntax, function catalog/semantics, layout/print/formatting rules, auditing output, or SDK/CLI APIs change.
- User-maintained modeling conventions: Keep `## Recommended Conventions` in `python/f8/skills/f8-modeling/SKILL.md` and `ts/skills/f8-modeling/SKILL.md` user-maintained; during routine doc or skill syncs, update only changed API or diagnostic identifiers and never delete, soften, or rewrite those conventions unless explicitly requested.
