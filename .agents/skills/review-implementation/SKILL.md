---
name: review-implementation
description: >-
  Report-only implementation review for code changes and draft specs.
  Use after implementation, before folding durable docs, or on demand for direct-execution changes;
  do not use to edit code or author skills.
---

# Implementation Review Workflow

## Core rules

- Operate read-only by reading, running checks, and probing; leave tracked files, `docs/specs/drafts/`, and git state untouched.
- Review against the draft spec in `docs/specs/drafts/` when present; otherwise review against the prompting request or design-doc item.
- Check the governing design doc or fix plan for explicitly accepted `AGENTS.md` architectural trade-offs, flagging only if the implementation widens their scope.
- Back every finding with `<file:line>`, concrete proof, and a concrete fix; drop speculative claims lacking code proof or an executed run.
- Rank behavioral claims by proof strength: asserted (insufficient) < `file:line` trace < executed probe or test against real code < live artifact reproduction.
- Report each defect once under its single most specific checklist item.

### Severity & verdicts

- `Blocker`: Soundness defect, `AGENTS.md` hard-rule or invariant breach, unmet or untested acceptance criterion, scope creep, or failed verification gate.
- `Minor`: Non-blocking hygiene, memory, or style issue with no correctness impact.
- `Flag`: Unapproved `AGENTS.md` architectural trade-off, ambiguity, or required `docs/architecture.md`, `README.md`, or repository-skill sync for Lead or user resolution.
- Issue `Changes required` on any `Blocker`, `Approve with flags` on zero `Blocker` and 1+ `Flag`, or `Approve` on zero `Blocker` and zero `Flag`.

## Review steps

### 1. Run verification gate

- Run the applicable `AGENTS.md` verification suite (including any extra checks declared in `docs/architecture.md`) and feed failures into step 2 as `Blocker` findings.

### 2. Check diff and spec conformance

- Inspect `git status --porcelain -uall` and `git diff HEAD` (staged and unstaged changes) against the review target and `AGENTS.md`.
- Map every acceptance criterion to its implementing code and covering test, or `met (inspection)` for docs, templates, and skills.
- Report missing tests for executable code, weak assertions that survive broken logic, or unspecified scope as `Blocker`.

### 3. Audit changed files

Audit every changed file against `AGENTS.md` and `docs/architecture.md` (when present):

- [ ] `AGENTS.md` `Hard rules` (`Blocker`): Any breach of `Hard rules`.
- [ ] `AGENTS.md` `Core principles` (`Blocker` or `Minor`): `Blocker` for soundness, boundary, source-of-truth, contract/IR, or public-API violations; `Minor` for internal naming, private helpers, or minimal-surface hygiene.
- [ ] `AGENTS.md` `Code standards & verification` for touched languages (`Blocker` or `Minor`): `Blocker` for safety, typing, boundary-validation, determinism, or FFI/stub parity defects; `Minor` for internal signatures or style conventions.
- [ ] Repository invariants (`Blocker` or `Flag`): `Blocker` for violated boundaries or invariants in `docs/architecture.md`; `Flag` when changes require syncing `docs/architecture.md`, `README.md`, or repository skills.
- [ ] Structural fit (`Flag`): Spec-compliant change hitting an unapproved `AGENTS.md` architectural trade-off; name the deeper structural mismatch and viable options.

### 4. Probe blast radius and edge cases

- When changes cross boundaries, trace serialized wire or schema shapes, cross-language contracts (Rust, PyO3, WASM, TypeScript), lifecycle ordering, and implicit downstream consumers.
- When edge cases or safety claims ("X already handles Y") remain unverified, probe real code in an external scratch directory and leave the worktree clean.
- When a check passes unexpectedly easily, verify the test or probe actually exercised the changed path.

### 5. Report verdict

- Emit the review using `Report template` below with a clear verdict and mapped acceptance criteria.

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

- [Blocker | Minor | Flag] `<file:line>`: <concise issue & evidence>. Fix: <actionable remediation>.
```
