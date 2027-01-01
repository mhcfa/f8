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
- Apply `AGENTS.md` `Architectural trade-offs`: execute clean origin-level reshapes and explicitly accepted trade-offs autonomously, and escalate any unapproved trade-off via `Skip and log` instead of bolting on workarounds or pausing the loop.
- Keep subagents out of git mutations and design-doc edits; handle draft-spec cleanup, skipped-increment reverts, design-doc skip logs, and local commits only in the Orchestrator, leaving pushes to the user.
- Before increment 1, run `git status --porcelain -uall` to confirm no unrelated edits exist aside from an untracked design doc, fix plan, or audit reports; stop immediately if unrelated edits exist.

## Increment loop

Repeat steps 1–5 sequentially for each actionable increment in the design doc or fix plan, skipping items already marked as awaiting user decision.
For `direct-execution` items, skip steps 1–2 and run steps 3–5 against the plan item directly.

### 1. Probe and draft spec (Spec Drafter subagent)

- Inspect the design doc and target modules, probing uncertain assumptions in an external scratch directory while leaving the repository clean.
- Save `docs/specs/drafts/YYYY-MM-DD-<increment-name>.md` using `Draft spec template`, or report an unapproved `AGENTS.md` architectural trade-off with probe evidence and options.

### 2. Probe and harden spec (Spec Prober subagent)

- Independently inspect the design doc, draft spec, and touched modules, verifying boundary contracts, edge cases, and non-trivial claims via external scratch probes.
- Edit only the draft spec to fix defects, or report an unapproved `AGENTS.md` architectural trade-off with probe evidence and options.

### 3. Implement (Implementer subagent)

- Implement only the hardened draft spec or direct-execution item in the same workspace.
- Cover every executable acceptance criterion with falsifiable tests, pass the `AGENTS.md` verification suite, and leave the draft spec, design doc, and git state untouched.
- Stop without adding a workaround and report evidence and options if implementation uncovers an unapproved `AGENTS.md` architectural trade-off (for example, on a `direct-execution` item).

### 4. Review (Reviewer subagent)

- Run `review-implementation` against the draft spec or direct-execution item and uncommitted diff in the same workspace.
- On `Changes required`: Re-dispatch a fresh Implementer with the findings and re-review with a fresh Reviewer while distinct blockers resolve; if repeated cycles stall on the same underlying blocker without progress after testing the shared premise per `AGENTS.md`, trigger `Skip and log`.
- On `Approve with flags`: Trigger `Skip and log` for any unapproved architectural `Flag`, carry durable-doc or skill-sync `Flag`s into step 5, and note other waived `Flag`s for the final report.
- Done when no `Blocker` or unapproved architectural `Flag` remains, or when `Skip and log` handles the increment.

### 5. Fold docs and commit (Orchestrator)

- Update `docs/architecture.md` only when module boundaries, layering, or domain invariants change, distilling concepts instead of appending increment details; sync any `README.md` or repository skill flagged in step 4.
- Re-run applicable doc or format checks whenever durable docs or skills change, then delete the finished draft spec when one exists.
- Explicitly stage this increment's code, test, and updated doc or skill paths rather than `git add -A`, leaving the design doc, fix plan, and audit reports unstaged.
- Create a local Conventional Commit per `AGENTS.md`, advancing only when `git status` is clean aside from the unstaged design doc, fix plan, or audit reports.

### Skip and log (Orchestrator)

Run this path whenever steps 1–4 report an unapproved `AGENTS.md` architectural trade-off or a stalled review blocker:

- Restore tracked files modified by this increment and delete only files created by this increment (including its draft spec), leaving the design doc, fix plan, and audit reports intact.
- Confirm `git status --porcelain -uall` is clean aside from the unstaged design doc, fix plan, or audit reports before continuing.
- Append unbolded `Key: value` bullets under the increment in the design doc or fix plan recording `Status: skipped`, `Conflict`, `Evidence`, and `Options` for user triage.
- Mark any later increment that depends on the skipped increment with `Status: blocked` referencing the skipped prerequisite, then continue the loop with remaining independent increments.

## Final report

- After all increments finish or are skipped, report landed commit hashes, skipped or blocked items (with the design doc or fix plan path where details were logged), waived `Minor` or non-architectural `Flag` notes, and final `git status`.
- Leave the design doc, fix plan, and audit reports unstaged for user triage, archival, or re-runs.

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
