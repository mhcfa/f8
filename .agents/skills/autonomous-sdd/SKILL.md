---
name: autonomous-sdd
description: >-
  Manual-only autonomous SDD loop from an agreed design doc or fix plan.
  Invoke explicitly (`/autonomous-sdd`) after co-designing a plan (`feature-design`) or audit fix plan (`codebase-audit`)
  to drive per-increment spec drafting, probing, implementation, review, and local commits;
  do not use for interactive design (`feature-design`) or standalone diff review (`review-implementation`).
disable-model-invocation: true
---

# Autonomous SDD Workflow

## Core rules

- Keep the Orchestrator thin for loop state; delegate reading, probing, spec work, implementation, and review to fresh-context subagents in the same workspace.
- Direct Spec Drafter and Spec Prober to apply their strongest codebase-grounded recommendation on local choices instead of asking the Orchestrator.
- Keep each increment focused on its design-doc goal without future-increment scaffolding or guards for unproven edge cases.
- Preserve real boundary handling and needed `AGENTS.md` origin-level reshapes; escalate instead of bolting on workarounds if a reshape contradicts the design doc.
- Pause and escalate to the user only on a fundamental design-doc contradiction, an architectural review `Flag`, or 2 failed review cycles.
- Keep subagents out of git mutations and design-doc edits; handle draft-spec deletion and local commits only in the Orchestrator, leaving pushes to the user.
- Before increment 1, run `git status --porcelain -uall` to confirm no unrelated edits exist aside from an untracked design doc or audit reports.

## Increment loop

Repeat steps 1–5 sequentially for each remaining increment in the design doc or fix plan.
For `direct-execution` items, skip steps 1–2 and run steps 3–5 against the plan item directly.

### 1. Probe and draft spec (Spec Drafter subagent)

- Inspect the design doc and target modules, probing uncertain assumptions in an external scratch directory while leaving the repository clean.
- Save `docs/specs/drafts/YYYY-MM-DD-<increment-name>.md` using `Draft spec template`, or escalate a fundamental design-doc contradiction.

### 2. Probe and harden spec (Spec Prober subagent)

- Independently inspect the design doc, draft spec, and touched modules, verifying boundary contracts, edge cases, and non-trivial claims via external scratch probes.
- Edit only the draft spec to fix defects, or escalate a fundamental design-doc contradiction.

### 3. Implement (Implementer subagent)

- Implement only the hardened draft spec or direct-execution item in the same workspace.
- Cover every executable acceptance criterion with falsifiable tests, pass the `AGENTS.md` verification suite, and leave the draft spec, design doc, and git state untouched.

### 4. Review (Reviewer subagent)

- Run `review-implementation` against the draft spec or direct-execution item and uncommitted diff in the same workspace.
- On `Changes required`: Re-dispatch a fresh Implementer with the findings and re-review with a fresh Reviewer; escalate to the user after 2 failed cycles.
- On `Approve with flags`: Escalate architectural `Flag`s to the user, carry durable-doc or skill-sync `Flag`s into step 5, and log other waived `Flag`s for the final report.
- Done when no `Blocker` or unresolved architectural `Flag` remains.

### 5. Fold docs and commit (Orchestrator)

- Reconcile lasting architectural, schema, DSL, or API changes into `docs/architecture.md`, and sync durable docs or skills flagged via `references/repo-checks.md`.
- Re-run applicable doc or format checks whenever durable docs or skills change, then delete the finished draft spec when one exists.
- Explicitly stage this increment's code, test, and updated doc or skill paths rather than `git add -A`, leaving any untracked design doc or audit reports unstaged.
- Create a local Conventional Commit per `AGENTS.md`, advancing only when `git status` is clean aside from untracked design docs or audit reports.

## Final report

- After the last increment commits, report landed commit hashes, waived `Minor` or non-architectural `Flag` notes, and final `git status`.
- Leave any untracked design doc or audit reports untouched for the user to archive or delete.

## Draft spec template

```markdown
# <Short Title>

## Scope

- In-scope: Concrete deliverables and behavioral changes.
- Out-of-scope: Deferred capabilities and deliberately avoided patterns.

## Design & Contracts

- Decisions & rationale: Chosen architecture, module boundary, or data structure and why.
- Invariants: Domain invariants, boundary contracts, and guarantees preserved.
- Data contracts: Compact type signatures or schemas for new or modified AST/IR nodes, traits, or public CLI/API contracts (omit if none).

## Acceptance Criteria

- Scenario 1: <Behavior / Error Case>
  - Given <precondition> / When <action> / Then <expected outcome>

## Tasks

1. <Vertical slice title>: Covering tests, implementation details, and affected file paths.
```
