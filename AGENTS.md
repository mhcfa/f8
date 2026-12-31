# Agent Guidelines

Read `docs/architecture.md` before planning or modifying code for module boundaries, domain invariants, and entrypoints.

## Workflow

- Before coding, surface architectural ambiguities, conflicting invariants, and cases where literal compliance defeats intent instead of silently picking a side.
- When existing structure forces bolted-on branches, cross-layer leaks, duplicated state, or awkward adapters, stop and propose a reshape-first plan before patching on top.
- Cover every executable behavior change with falsifiable tests, and reproduce bug fixes with a failing test before editing production code.
- After two failed attempts sharing one assumption, stop, test the shared premise directly, and revert refuted changes without leaving defensive guards behind.

## Hard rules

- Never suppress tooling (`#[allow(...)]`, `# type: ignore`, `oxlint-disable`) without user approval and an inline reason.
- Never add compatibility shims (`#[deprecated]`, transition wrappers, `_v2` functions, placeholder stubs); update callers in place and add public Python (`__all__`) deprecations only when requested.
- Never patch symptoms downstream; fix defects at the origin without input-specific branches, silent fallback masks, validation bypass flags, or single-use callsite patches.
- Never use `unwrap`/`expect` outside tests, bare `except:`, or silently swallowed exceptions.
- Never leave placeholders or debug macros (`todo!()`, `unimplemented!()`, `dbg!()`) or use glob imports outside tests.
- Never use wildcard arms (`_ =>`) when matching AST, IR, or domain enums in compiler passes, emitters, or PyO3 bridges so new variants fail compilation everywhere.
- Must pass the applicable verification suite below before reporting work complete.

## Core principles

- Extend or reshape existing types and passes in place rather than adding parallel mechanisms, extra layers, or speculative generality.
- Define each domain concept once and import it everywhere; duplicated domain knowledge is a defect, whereas incidental similarity is not.
- Keep one canonical, strict representation per concept in core modules, IR, and schemas without implicit fallbacks or untyped dicts; confine ergonomics to outer adapters.
- Enforce uniform validation, error policies, and `0`/`1`/`N` boundary handling across sibling modules unless a domain invariant requires divergence.
- Keep module dependencies unidirectional so foundational modules consume only upstream outputs and stay free of higher-level layers or unexpected I/O.
- Use explicit inputs and outputs without hidden side effects, global mutable state, or mutable default arguments.
- Make invalid states unrepresentable with enums, `Literal` types, newtypes, and typed models instead of `bool` parameters or string heuristics outside parse/ingest boundaries.
- Match sibling naming, parameter order, API shapes, and test idioms without copying rule violations.
- Avoid dead code, commented-out tombstones, and single-use abstractions; abstract on the second real caller, not the first.

## Code standards & verification

### Python (3.12+)

- Enforce `pyright` strict with explicit `-> None`, typed models (`TypedDict`, frozen dataclasses, Pydantic) over `dict[str, Any]`, and no bare `Any`.
- Raise structured diagnostics with context attributes and preserve causes via `raise ... from err`.

### Rust & PyO3 (2024 edition)

- Propagate `thiserror` diagnostics via `?`, and prefer `.get()` or pattern matching over indexing.
- Use `IndexMap`/`IndexSet` over `HashMap`/`HashSet` wherever iteration, layout, IR, or serialization order matters.
- Borrow concrete types (`&str`, `&[T]`, `Cow`) in internal passes and restrict `impl Into`/`impl AsRef` to public facades.
- Keep `_core.pyi` synced with PyO3 exports and exceptions (`py.typed` present), release the GIL on CPU-bound work, and use `memoryview`/`bytes` buffer protocols for bulk data.

### TypeScript & React

- Parse external inputs, search params, and network payloads with `zod` instead of unverified `as` casts.
- Pass `ref` directly as a prop (`React.RefAttributes<T>`) without `React.forwardRef`; compose variants with `cva`, merge classes with `cn`, and use semantic theme tokens.

### Verification suite

- Python: `uv run ruff check . && uv run ruff format --check . && uv run pyright && uv run pytest` (run `uv run maturin develop` first in PyO3 repos after Rust changes).
- Rust: `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
- TypeScript & React: `pnpm typecheck && pnpm lint && pnpm format:check && pnpm build` (run `pnpm build` first when TS imports generated or WASM artifacts; run `pnpm test` when defined).

## Writing & git

- On agent instructions (`AGENTS.md`, `SKILL.md`, `references/`), write calm, direct imperative sentences (`skill-authoring`), keeping `Key: value` for lookup maps and structured templates.
- Keep `docs/architecture.md` concept-level and concise (module boundaries, layering, domain invariants, entrypoints) because every task reads it; leave API catalogs, flags, constants, and internal details in code, `README.md`, or skills.
- On internal docs, specs, and reports (`docs/architecture.md`, `docs/design/`, `docs/specs/drafts/`, `docs/issues/`), use clear headings and one point per bullet with unbolded `Key: value` labels.
- On reader-facing docs and copy (`README.md`, CLI/UI text, user deliverables), write plain prose calibrated to the reader without internal `Key: value` shorthand.
- Cite workspace files in backticks (no Markdown links) and omit LaTeX across internal docs and agent instructions unless requested.
- Follow Conventional Commits (`<type>(<scope>): <summary>`) in imperative lowercase without a trailing period; separate a contiguous hyphen-bullet body with a blank line, using scopes from `docs/architecture.md` or `git log`.
