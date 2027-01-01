# Agent Guidelines

Read `docs/architecture.md` before planning or modifying code for how the repository works, module boundaries, and domain invariants.

## Workflow

- Before coding, surface ambiguities and cases where literal compliance defeats intent instead of silently picking a side.
- Cover every executable behavior change with falsifiable tests, and reproduce bug fixes with a failing test before editing production code.
- After two failed attempts sharing one assumption, stop, test the shared premise directly, and revert refuted changes without leaving defensive guards behind.

### Architectural trade-offs

An architectural trade-off exists when no clean, origin-level implementation fits the agreed plan and existing architecture because every viable path forces either:

- An architectural concession: breaking `Hard rules`, `Core principles`, or `docs/architecture.md` invariants via workarounds, awkward adapters, or tooling suppressions (for example, around an upstream bug or limitation).
- An unplanned structural change: altering module boundaries, dependency direction, external dependencies, domain invariants, or public or wire contracts beyond the agreed plan.

Apply this boundary consistently across interactive and autonomous work:

- Never resolve an unplanned architectural trade-off silently; stop and present concrete options and trade-offs (or follow the active workflow's escalation rule), proposing a reshape-first plan over patching on top.
- Proceed without escalating when a clean origin-level reshape preserves `docs/architecture.md` invariants and plan intent, or when the user explicitly accepted the trade-off in the design doc or fix plan.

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
- Repository checks: Also run any extra verification gates declared in `docs/architecture.md`.

## Writing & git

- On agent instructions (`AGENTS.md`, `SKILL.md`, `references/`), write calm, direct imperative sentences (`skill-authoring`), keeping `Key: value` for lookup maps and structured templates.
- Keep `docs/architecture.md` minimal (how the repo works, module or layer boundaries, domain invariants beyond `AGENTS.md`, and any extra verification gates) because every task reads it; omit folder trees, diagrams, tech-stack or API catalogs, deferred scope, and inspectable details.
- On internal docs, specs, and reports (`docs/architecture.md`, `docs/design/`, `docs/specs/drafts/`, `docs/issues/`), use clear headings and one point per bullet with unbolded `Key: value` labels.
- On reader-facing docs and copy (`README.md`, CLI/UI text, user deliverables), write plain prose calibrated to the reader without internal `Key: value` shorthand.
- Cite workspace files in backticks (no Markdown links) and omit LaTeX across internal docs and agent instructions unless requested.
- Follow Conventional Commits (`<type>(<scope>): <summary>`) in imperative lowercase without a trailing period; separate a contiguous hyphen-bullet body with a blank line, using scopes from `git log`.
