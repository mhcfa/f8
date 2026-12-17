---
name: repo-cleanup
description: >-
  Manual-only full-codebase quality audit and batched cleanup workflow.
  Invoke only on explicit user request (`/repo-cleanup`) to audit a repository
  against `AGENTS.md` and land approved cleanup batches; do not use for routine
  feature work, single bug fixes, or diff reviews (`review-implementation`).
disable-model-invocation: true
---

# Repository Cleanup Workflow

## Core rules

- Manual-only scope: Run only on explicit user invocation. When an active `docs/specs/drafts/YYYY-MM-DD-code-audit.md` already exists, offer to resume it unless the user requests a fresh audit.
- Lead custody: Only the Lead Orchestrator authors, updates, or deletes the audit checklist and creates local commits. Keep subagents out of checklist edits and git mutations, and leave pushing to the user.
- Evidence and worthiness bar: Require every finding to cite `<file:line>`, concrete proof via code trace or scratch probe, and a minimal behavior-preserving fix. Drop speculative issues, style churn, and low-ROI abstractions, recording vetted non-issues under `Probed & Dismissed`.
- Track boundary: Classify findings using the `AGENTS.md` `Spec-driven` and `Direct execution` criteria.
  - Tag as `Track: SDD` only fixes that alter external or durable contracts, documented user-facing behavior, or architectural trade-offs.
  - Keep contained workspace-internal refactors on `Track: direct`, including unpublished crate `pub` types or private package exports updated atomically with their in-repo callers.
  - Keep `SDD` items out of automatic batch execution and run them individually via `spec-driven-development` only when the user opts in.

## Phase 1: Parallel Audit & Checklist (Lead Orchestrator)

### 1. Run baseline mechanical checks

- Read `AGENTS.md`, `docs/architecture.md`, and `.agents/skills/review-implementation/references/repo-checks.md` when present to map modules and invariants.
- Run the applicable verification suite from `AGENTS.md` plus targeted searches for tooling suppressions, debug macros, unfinished placeholders, and repo-specific banned APIs.
- Done when baseline gate outputs and module partition boundaries are recorded before dispatching auditors.

### 2. Fan out report-only auditors

- Partition the codebase by crate, package, or top-level module boundary and dispatch parallel fresh-context subagents, one per partition.
- Instruct each auditor to:
  - Audit its partition against `AGENTS.md`, `docs/architecture.md`, and `repo-checks.md` when present, focusing on defects, missing falsifiable tests, invariant gaps, and duplication missed by baseline tools.
  - Stay report-only: read files, run targeted read-only checks, or execute temporary probes in the scratch directory outside the repo; leave tracked files, draft files, and git state untouched.
  - Filter candidates for concrete payoff without over-engineering; tag `Track: SDD` only for `AGENTS.md` `Spec-driven` changes and keep contained internal refactors `Track: direct`.
  - Return verified findings, a `Probed & Dismissed` list, and a brief inventory of shared helpers or cross-boundary seams for cross-slice consolidation.
- Done when every partition auditor has reported back and `git status` shows no modifications.

### 3. Synthesize and write the draft checklist

- Deduplicate overlapping findings across partitions, cross-check shared-helper inventories for cross-module SSOT consolidation, and verify every cited `<file:line>` and severity tier (`P0`, `P1`, `P2`).
- Group `direct` items into cohesive module-scoped batches with explicit verification gates from `AGENTS.md`, isolating all `SDD` items in a final batch.
- Write `docs/specs/drafts/YYYY-MM-DD-code-audit.md` using the template below and keep it untracked.
- Done when the checklist is written and the user reviews and selects which batches to execute before Phase 2 begins.

## Phase 2: Sequential Batch Execution (Lead Orchestrator)

### 4. Verify clean working tree

- Inspect `git status --porcelain -uall` before starting the first approved batch.
- When unrelated modified or untracked files exist besides the active audit checklist, stop and ask the user to commit, stash, or clean them first.
- Done when the working tree is clean aside from the untracked checklist file.

### 5. Execute selected batches sequentially

Run each approved `direct` batch in order. When the user approves an `SDD` item, execute it through `spec-driven-development` instead of this loop.

- **Implement (fresh Implementer subagent)**:
  - Dispatch a fresh subagent in the same workspace with the active batch's checklist items and verification commands, instructing it to:
    - Locate targets by symbol and context using line numbers as hints, implement only the batch's items under `AGENTS.md`, and add falsifiable tests reproducing any bugs first.
    - Pass the batch verification gate, remove scratch files, leave the checklist and git state untouched, and return changed files plus gate output.
    - Stop and report to Lead if an item is already resolved, contradicts current code, or requires an external or durable contract change so Lead can update the checklist or reclassify it as `SDD`.
- **Review (fresh independent Reviewer subagent)**:
  - Dispatch a fresh subagent in the same workspace instructed to run `review-implementation` against the active batch items in `docs/specs/drafts/YYYY-MM-DD-code-audit.md` and the uncommitted diff.
- **Adjudicate verdict (Lead Orchestrator)**:
  - `Changes required`: Re-dispatch Implementer with the `Blocker` findings, then re-run a fresh Reviewer. Escalate to the user after 2 failed cycles.
  - `Flag` items: Fold durable docs-impact flags into `docs/architecture.md` or packaged docs before committing; stop and ask the user on scope, published-API, or architectural trade-off flags instead of committing past them.
  - `Minor` items: Run one focused Implementer cleanup pass and re-run the batch verification gate, or record an explicit waiver reason in the batch summary.
- **Commit and checkpoint (Lead Orchestrator)**:
  - Confirm the verification gate passed on the final diff, then stage only the batch's touched code, test, and durable doc paths explicitly; never run `git add -A` or stage the draft checklist.
  - Commit locally using `AGENTS.md` Conventional Commits format, mark completed items `[x]` in the checklist, and advance to the next selected batch.
- Done when every selected batch is committed locally and marked `[x]` in the checklist.

### 6. Finalize checklist and report

- When all checklist items are completed or explicitly closed out, delete `docs/specs/drafts/YYYY-MM-DD-code-audit.md`. When deferred batches remain, keep the checklist untracked for a later session.
- Report landed commit hashes, waived `Minor` items, any deferred or escalated items, and final `git status`.
- Done when no stray changes remain in the working tree and every selected batch is accounted for.

## Draft checklist template

```markdown
# Code Quality Audit Checklist

Scope: Production code and missing defect/edge-case tests across `<modules / packages / crates>`, audited against `AGENTS.md`, `docs/architecture.md`, and `repo-checks.md` (when present).
Lifecycle: Ephemeral draft checklist; keep untracked during batch commits and delete once all selected batches finish.

Baseline mechanical checks:

- Tooling suppressions, banned APIs, debug macros, placeholders: `<count / clean>`.
- Static gates: `<applicable AGENTS.md verification commands>` `<clean / failing details>`.

Summary: `<N>` P0 (`<d>` `direct`, `<s>` `SDD`), `<N>` P1 (`<d>` `direct`, `<s>` `SDD`), `<N>` P2 (`<d>` `direct`, `<s>` `SDD`).

## P0: Hard-rule violations, security/integrity, and correctness/OOM bugs

- [ ] **P0-1: <Imperative fix summary>**
  - Scope: `<module / package / crate>`
  - Location: `<path:lines>`
  - Rule: `<AGENTS.md / docs/architecture.md / repo-checks.md reference>`
  - Evidence: `<Concrete defect proof from code trace or scratch probe>`
  - Missing tests: `<Falsifiable tests to add, or None (structural)>`
  - Smallest fix: `<Minimal origin-level fix>`
  - Track: `<direct | SDD (contract or trade-off reason)>`

## P1: High-leverage correctness, parity, and structural debt

- [ ] **P1-1: <Imperative fix summary>**
  - Scope: `<module / package / crate>`
  - Location: `<path:lines>`
  - Rule: `<AGENTS.md / docs/architecture.md / repo-checks.md reference>`
  - Evidence: `<Concrete proof>`
  - Missing tests: `<Falsifiable tests to add, or None (structural)>`
  - Smallest fix: `<Minimal origin-level fix>`
  - Track: `<direct | SDD (contract or trade-off reason)>`

## P2: Targeted surgical hygiene and coverage wins

- [ ] **P2-1: <Imperative fix summary>**
  - Scope: `<module / package / crate>` | Location: `<path:lines>`
  - Rule: `<Rule reference>`
  - Smallest fix: `<Minimal fix and covering test>`
  - Track: `<direct | SDD (contract or trade-off reason)>`

## Probed & Dismissed (do not re-litigate)

- `<module / path>`: `<Verified sound or declined reason>`.

## Suggested Cleanup Batches

1. **Batch 1 (<scope>, `direct`)**: `P0-1`, `P0-2`.
   - Gate: `<Applicable AGENTS.md verification commands>`.
2. **Batch N (`SDD`, approve individually via `spec-driven-development`)**: `<IDs>`.
   - Gate: Run via `spec-driven-development` before implementation.
```
