# Agent Guidelines

Read `docs/architecture.md` before planning or modifying code for module boundaries, domain invariants, and entrypoints.

## Workflow

- Design alignment: Surface architectural ambiguities, conflicting invariants, and cases where literal compliance defeats intent before coding; never silently pick a side.
- Architectural tension: When existing structure forces bolted-on branches, cross-layer leaks, duplicated state, or awkward adapters, stop and propose a reshape-first plan before patching on top.
- Testing: Cover every executable behavior change with falsifiable tests; reproduce bug fixes with a failing test before editing production code.
- Debugging: After two failed attempts sharing one assumption, stop, state and test the shared premise directly, and revert refuted changes without leaving defensive guards behind.

## Hard rules

- Never suppress tooling (`#[allow(...)]`, `# type: ignore`, `oxlint-disable`) without user approval and an inline reason.
- Never add compatibility shims (`#[deprecated]`, transition wrappers, `_v2` functions, placeholder stubs); update callers in place and add public Python (`__all__`) deprecations only when requested.
- Never patch symptoms downstream: fix defects at the origin without input-specific branches, silent fallback masks, validation bypass flags, or single-use callsite patches.
- Never use `unwrap`/`expect` outside tests, bare `except:`, or silently swallowed exceptions.
- Never leave placeholders or debug macros (`todo!()`, `unimplemented!()`, `dbg!()`) or use glob imports outside tests.
- Never use wildcard arms (`_ =>`) when matching AST, IR, or domain enums in compiler passes, emitters, or PyO3 bridges so new variants fail compilation everywhere.
- Must pass the applicable verification suite below before reporting work complete.

## Core principles

- Simplicity & unification: Extend or reshape existing types and passes in place over adding parallel mechanisms, extra layers, or speculative generality.
- Single source of truth: Define each domain concept once and import it everywhere; duplicated domain knowledge is a defect, incidental similarity is not.
- Canonical contracts & IR: Keep one strict representation per concept in core modules, IR, and schemas without implicit fallbacks or untyped dicts; confine ergonomics to outer adapters.
- Behavioral symmetry: Enforce uniform validation, error policies, and `0`/`1`/`N` boundary handling across sibling modules unless a domain invariant requires divergence.
- Clean boundaries: Keep dependencies unidirectional; foundational modules consume only upstream outputs and stay free of higher-level layers or unexpected I/O.
- Pure data flow: Use explicit inputs and outputs without hidden side effects, global mutable state, or mutable default arguments.
- Invalid states unrepresentable: Prefer enums, `Literal` types, newtypes, and typed models over `bool` parameters or string heuristics outside parse/ingest boundaries.
- Consistent conventions: Match sibling naming, parameter order, API shapes, and test idioms without copying rule violations.
- Minimal surface: Avoid dead code, commented-out tombstones, and single-use abstractions; abstract on the second real caller, not the first.

## Code standards & verification

### Python (3.12+)

- Strict typing: Enforce `pyright` strict with explicit `-> None`, typed models (`TypedDict`, frozen dataclasses, Pydantic) over `dict[str, Any]`, and no bare `Any`.
- Exceptions: Raise structured diagnostics with context attributes and preserve causes via `raise ... from err`.

### Rust & PyO3 (2024 edition)

- Error & panic safety: Propagate `thiserror` diagnostics via `?`; prefer `.get()` or pattern matching over indexing.
- Deterministic output: Use `IndexMap`/`IndexSet` over `HashMap`/`HashSet` wherever iteration, layout, IR, or serialization order matters.
- Signatures: Borrow concrete types (`&str`, `&[T]`, `Cow`) in internal passes and restrict `impl Into`/`impl AsRef` to public facades.
- PyO3 bridges & stubs: Keep `_core.pyi` synced with exports and exceptions (`py.typed` present), release the GIL on CPU-bound work, and use `memoryview`/`bytes` buffer protocols for bulk data.

### TypeScript & React

- Boundary validation: Parse external inputs, search params, and network payloads with `zod` instead of unverified `as` casts.
- React 19 & styling: Pass `ref` directly as a prop (`React.RefAttributes<T>`) without `React.forwardRef`, compose variants with `cva`, merge classes with `cn`, and use semantic theme tokens.

### Verification suite

- Python: `uv run ruff check . && uv run ruff format --check . && uv run pyright && uv run pytest` (run `uv run maturin develop` first in PyO3 repos after Rust changes).
- Rust: `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
- TypeScript & React: `pnpm typecheck && pnpm lint && pnpm format:check && pnpm build`

## Writing & git

- Writing style: Group by clear headings, keep one point per bullet with unbolded `Key: value` labels, cite files in backticks (no Markdown links), and omit LaTeX.
- Commits: Follow Conventional Commits (`<type>(<scope>): <summary>`), imperative lowercase with no trailing period, blank line before contiguous hyphen-bullet body, matching scopes in `docs/architecture.md` or `git log`.
