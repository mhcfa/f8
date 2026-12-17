# Agent Guidelines

## Architecture & workspace

- `docs/architecture.md` & `README.md`: Module boundaries, domain invariants, packaged skills, and CLI/API entrypoints. Read `docs/architecture.md` before planning or modifying code.
- `docs/specs/drafts/`: Ephemeral task specs for active work.
- `.agents/skills/`: Bundled agent skills and optional `.agents/skills/review-implementation/references/repo-checks.md` for repository-specific review checks.

## Rule vocabulary

- `Never` / `Must`: Hard rule. No exceptions without explicit user approval.
- `Prefer` / `Default to` / unqualified principle: Judgment call. Deviate only with a stated reason; surface trade-offs instead of choosing silently.

## Workflow

- Spec-driven: Invoke `spec-driven-development` when a change needs formal pre-alignment across a durable contract or multi-step design.
  - Trigger on external or durable contract changes: published APIs, CLI interfaces, wire or file schemas, core AST/IR/DSL, or architectural layering.
  - Trigger on competing architectural trade-offs or work spanning multiple independently verifiable increments.
- Direct execution: Handle contained single-increment work directly without draft specs or subagents when external contracts stay intact.
  - Apply to bug fixes, self-contained features, doc or skill updates, and contained internal refactors.
  - Keep refactors direct when reshaping workspace-internal symbols, such as unpublished crate `pub` types or private package exports, whose in-repo callers update together.
  - Settle minor local design choices via `Design alignment`; escalate to `spec-driven-development` only when a durable contract or architectural trade-off emerges.
- Pre-design probing: Verify load-bearing assumptions before proposing a design, refactor, or feature; skip probes when code, types, and tests already prove the behavior.
  - Codebase & pinned dependencies: Inspect real callers, invariants, and installed library APIs or sources instead of designing from memory or speculative edge cases.
  - Self-verifiable probes: When runtime, compiler, CLI, or layout behavior is uncertain, run a minimal throwaway probe in scratch outside the worktree before designing or asking.
  - User-assisted probes: When external tools cannot be observed (e.g., desktop viewers, native UI), generate a minimal scratch probe artifact with targeted checks and fold user findings into the design.
  - Stopping rule: Separate verified facts from inferences and open unknowns, and stop probing once every load-bearing assumption is verified or surfaced for decision.
- Design alignment: Surface architectural ambiguities, conflicting instructions or invariants, and cases where literal compliance defeats intent before coding; never silently pick a side.
- Architectural tension: When existing structure would force the change into bolted-on branches, cross-layer leaks, duplicated state, or awkward adapters, stop before patching on top, even for a scoped request. Name the structural mismatch and propose a reshape-first plan (or explicit trade-off) for approval.
- Testing: Every executable behavior change requires falsifiable tests that fail if the behavior regresses. For bug fixes, reproduce the defect with a failing test before changing production code to confirm root cause.
- Debugging: After two failed attempts sharing one assumption, stop: state the shared premise explicitly and test it directly before writing another fix. Revert changes from refuted hypotheses; never leave "might help" guards behind.

## Hard rules

- Never suppress tooling (`#[allow(...)]`, `# type: ignore`, `# pyright: ignore`, `# noqa`, `eslint-disable`, `oxlint-disable`, `@ts-ignore`, `@ts-expect-error`) without user approval and an inline reason.
- Never add compatibility shims (`#[deprecated]`, `@deprecated`, transition wrappers, old-name re-exports, `_v2` functions, or placeholder stubs). Update callers in place; add public Python (`__all__`) deprecations only when requested.
- Never patch symptoms downstream: fix defects at the origin (parser, ingest, IR, schema, solver). Never add input- or test-specific branches, silent fallback masks (permissive `.get()`, lossy `.ok()`), validation bypass flags (`skip_validation`, `force`), or single-use callsite patches.
- Never use `unwrap` / `expect` outside tests, bare `except:`, or silently swallowed exceptions.
- Never leave unfinished placeholders or debug macros (`todo!()`, `unimplemented!()`, `dbg!()`) or use glob imports outside tests.
- Never use wildcard arms (`_ =>`) when matching AST, IR, or domain enums in compiler passes, emitters, or PyO3 bridges, so new variants fail compilation at every match site.
- Must keep active draft specs in `docs/specs/drafts/` during post-implementation review and delete finished specs when preparing a commit.
- Must pass the applicable verification suite (below) before reporting work complete.

## Core principles

- Simplicity & unification: Prefer the smallest unified design that fits current requirements. Extend or reshape existing types and passes in place over adding parallel mechanisms, extra layers, or speculative generality; every new concept must earn its complexity.
- Single source of truth: Define each concept (type, ID, schema, coordinate mapping, error) once and import it everywhere. Duplicated domain knowledge is a defect; incidental code similarity is not.
- Canonical contracts & IR: One representation per concept in core modules, IR, and schemas; no implicit fallbacks, untyped dicts, or syntactic sugar. Confine ergonomics to outer adapters (presets, SDKs, UI wrappers).
- Behavioral symmetry & uniformity: Enforce uniform validation strictness, error policies, and boundary semantics across sibling modules and entrypoints; handle variants and boundary sizes (`0`, `1`, `N`) via general logic without ad-hoc carve-outs unless a domain invariant requires divergence.
- Clean boundaries: Unidirectional dependencies. Modules and passes consume only upstream outputs; foundational modules stay free of higher-level presets, application layers, and unexpected I/O.
- Pure data flow: Explicit inputs and outputs; never use hidden side effects, global mutable state, or mutable default arguments.
- Invalid states unrepresentable: Prefer enums, `Literal` types, interned IDs, newtypes, frozen dataclasses, and Pydantic/Zod models over string heuristics and `bool` flags (`2`-variant enum/union over `bool` parameter). Never inspect strings to infer semantics outside lexer/parser/ingest boundaries.
- Consistent conventions: Match established naming, parameter order, CLI/API shapes, and test idioms across sibling modules (never by copying a rule violation).
- Minimal surface: No dead code, commented-out tombstones, or single-use helper/trait abstractions. Abstract on the second real caller, not the first.

## Code standards & verification

### Python (3.12+)

- Strict typing: `pyright` strict, explicit `-> None`, `TypedDict` / frozen dataclasses / Pydantic models over `dict[str, Any]`, no bare `Any`.
- Exceptions: Structured diagnostics with context attributes; preserve cause via `raise ... from err`.

### Rust & PyO3 (2024 edition)

- Error & panic safety: `thiserror` diagnostics propagated via `?`; prefer `.get()` or pattern matching over indexing.
- Deterministic output: `IndexMap` / `IndexSet` over `HashMap` / `HashSet` wherever iteration, layout, IR, or serialization order matters; identical input must yield identical bytes.
- Signatures & style: Concrete types (`&str`, `&[T]`, `Cow`) over cloning in internal passes; `impl Into` / `impl AsRef` only at public facades. Group imports `std`, external, crate-local.
- PyO3 bridges & stubs: Keep `_core.pyi` synchronized with exports and exceptions (`py.typed` present), release GIL (`py.allow_threads` / `py.detach`) on CPU-bound work, and use `memoryview` / `bytes` buffer protocols for bulk data.

### TypeScript & React

- Strict module & promise hygiene: `import type` for type-only imports (`verbatimModuleSyntax`), zero unused locals/parameters, and zero floating or misused promises (`oxlint` type-aware).
- Boundary validation: Parse external inputs, search params, and network payloads via `zod` schemas rather than unverified type assertions (`as`).
- React 19 & styling: Pass `ref` directly as a prop (`React.RefAttributes<T>`) without `React.forwardRef`; compose variants with `cva`, merge classes with `cn`, and use semantic theme tokens over hardcoded values.

### Verification suite

- Python (any Python change; run `uv run maturin develop` first in PyO3 repos after any Rust change):
  - `uv run ruff check .` && `uv run ruff format --check .`
  - `uv run pyright`
  - `uv run pytest`
- Rust (any Rust change):
  - `cargo test`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo fmt --check`
- TypeScript & React (any TypeScript/UI change):
  - `pnpm typecheck`
  - `pnpm lint`
  - `pnpm format:check`
  - `pnpm build`
- Docs/skill-only changes: No suite required.

## Writing style

Match prose register to the artifact's audience and lifecycle:

- Internal docs, specs, logs, docstrings & commits (`docs/architecture.md`, `docs/specs/drafts/`, state logs, docstrings, commit bodies): Telegraphic and high-density. Favor bulleted lists, terse fragments, compact tables, sentence case, and `Key: value` labels; omit narrative filler, pleasantries, and redundant conclusions.
- Agent instructions (`AGENTS.md`, `SKILL.md`, `references/`): Calm, atomic imperative sentences. State one concise rule and its reason per leaf bullet, front-load applicability conditions (`When X:`), and refactor overgrown bullets instead of appending parenthetical or em-dash caveats (`skill-authoring`).
- User- & reader-facing surfaces (`README.md`, CLI/UI copy, rendered deliverables): Clear, plain prose calibrated to the reader; never expose internal `Key: value` shorthand or repository scaffolding.
- Shared mechanical hygiene (internal docs & agent instructions): Cite workspace documents and code files by backticked path (no Markdown hyperlinks), and avoid LaTeX math (`$...$`, `$$...$$`, `\frac`, `\text`) unless requested.

## Git conventions

- Conventional commits: Follow `<type>(<scope>): <summary>`.
  - Types: `feat`, `fix`, `chore`, `refactor`, `docs`, `test`, `perf`.
  - Scopes: Target package, crate, module, or domain (e.g., `core`, `compiler`, `schemas`, `python`, `sdk`, `web`, `ui`, `cli`, `sync`, `skill`, `docs`, `config`, `tests`).
  - Format: Imperative mood, lowercase, no trailing period. Blank line before body. Contiguous hyphen bullets (`- `).
