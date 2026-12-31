---
name: review-implementation
description: >-
  Report-only implementation review for code changes and draft specs.
  Use after implementation, before folding durable docs, or on demand for direct-execution changes;
  do not use to edit code or author skills.
---

# Implementation Review Workflow

## Core rules

- Operate read-only by reading, running checks, and probing; never edit tracked files, `docs/specs/drafts/`, or git state.
- Review against the draft spec in `docs/specs/drafts/` when one exists; otherwise review against the user request that prompted the change.
- Back every finding with `<file:line>`, concrete proof, and a concrete fix, dropping speculative "could break if..." claims lacking code proof or an executed run.
- Rank behavioral claims by proof strength: asserted (insufficient) < `file:line` trace < executed probe/test against real code < live artifact reproduction.
- Report each defect once under the single most specific checklist item.

### Severity & verdicts

- `Blocker` (blocks approval): Soundness defect, hard-rule breach (`AGENTS.md`), contract/phase invariant breach, unmet or untested acceptance criterion, scope creep, or verification gate failure.
- `Minor` (non-blocking): Hygiene, memory, or style issue with no correctness impact.
- `Flag` (non-blocking): Architectural trade-off or ambiguity requiring Lead Orchestrator or user decision.
- Issue `Changes required` on any `Blocker`, `Approve with flags` with zero `Blocker` and 1+ `Flag`, or `Approve` with zero `Blocker` and zero `Flag`.

## Review steps

### 1. Run verification gate

- Run the applicable `AGENTS.md` verification suite and feed test output into step 2; treat any failure as a `Blocker`.

### 2. Check diff and spec conformance

- Inspect `git status --porcelain -uall` and `git diff HEAD` (staged and unstaged changes) against the review target and `AGENTS.md`.
- Map every acceptance criterion to its implementing code and covering test (or `met (inspection)` for documentation, template prose, and skill criteria).
- Flag missing tests for executable code, weak assertions that pass even if logic breaks, or unspecified scope as `Blocker`.

### 3. Audit changed files

- Audit every changed file against the checklist below, `AGENTS.md`, and `references/repo-checks.md` when present in this skill directory.

### 4. Probe blast radius and edge cases

- When changes cross boundaries, look past direct symbol callers for serialized JSON/wire/schema shapes, cross-language boundaries (Rust/PyO3/Python stubs, TypeScript/Zod contracts), ordering or lifecycle assumptions, and implicit downstream consumers.
- When the diff introduces complex edge cases or unverified safety claims ("X already handles Y"), run a temporary probe script outside the worktree (e.g., the scratch directory) importing real code rather than trusting a prose trace, and leave no scratch files in the repository.
- When a check passes unexpectedly easily, confirm the test or probe actually exercised the changed path.

## Review checklist

Audit every changed file against `AGENTS.md` (single source of truth for rules) and classify findings as follows:

- [ ] `AGENTS.md` `Hard rules` (`Blocker`): Suppressions, shims, origin-only fixes, error/panic hygiene, placeholders/debug macros/glob imports, exhaustive enum matching.
- [ ] `AGENTS.md` `Core principles` (`Blocker` or `Minor`): `Blocker` for soundness, boundary, source-of-truth, contract/IR, or public-API violations; `Minor` for internal naming, private helpers, or minimal-surface hygiene.
- [ ] `AGENTS.md` `Code standards` for touched languages (`Blocker` or `Minor`): `Blocker` for safety, typing, boundary-validation, determinism, or FFI/stub parity defects; `Minor` for internal signatures or style conventions.
- [ ] Repository invariants (`Blocker`): Domain invariants in `docs/architecture.md` and `references/repo-checks.md` (when present).
- [ ] Structural fit (`Flag`): Change conforms to the request or spec but relies on awkward adapters, parallel state, or cross-layer seams; name the deeper structural mismatch for Lead Orchestrator or user consideration.

## Report template

```markdown
# Implementation Review: <Spec Title | Change Summary>

## Verdict: `<Changes required | Approve with flags | Approve>`

<One-line rationale.>

## Verification & Spec Conformance

- Verification gate: `<Pass | Fail (with failing command & output)>`
- Acceptance criteria:
  - `<Scenario 1>`: `met` (`<impl_file:line>`, `<test_file:line | inspection>`)
  - `<Scenario 2>`: `unmet / untested` (<reason>)

## Findings

- [Blocker | Minor | Flag] `<file:line>` — <concise issue & evidence>. Fix: <actionable remediation>.
```
