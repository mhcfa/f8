---
name: autonomous-sdd
description: >-
  Manual-only autonomous multi-increment SDD loop from an agreed design doc.
  Invoke explicitly (`/autonomous-sdd`) after co-designing a design doc to drive
  per-increment spec drafting, spec probing, implementation, review, and local commits;
  do not use for interactive design (`spec-driven-development`) or standalone diff review (`review-implementation`).
disable-model-invocation: true
---

# Autonomous SDD Workflow

## Core rules

- Keep the Orchestrator thin so context stays on loop state; delegate code reading, probing, spec work, implementation, and review to fresh-context subagents in the same workspace.
- Direct Spec Drafter and Spec Prober to apply their strongest codebase-grounded recommendation on local design choices instead of asking the Orchestrator.
- Scope each increment to the simplest clean design satisfying its design-doc contracts and `AGENTS.md` invariants, omitting future-increment scaffolding and guards for unproven edge cases.
- Keep contract soundness, real boundary handling, and needed origin-level reshapes intact; escalate instead of bolting on workarounds if a clean reshape contradicts the design doc.
- Pause and escalate to the user only on a fundamental architectural contradiction with the design doc, an architectural review `Flag`, or repeated review cycle failures.
- Keep subagents out of git mutations and design-doc edits; handle draft-spec deletion and local commits solely in the Orchestrator, leaving pushes to the user.
- Before starting the first increment, verify via `git status --porcelain -uall` that no unrelated edits exist aside from an untracked design doc so every increment diff stays isolated.

## Increment loop

Repeat steps 1 through 5 sequentially for each remaining increment in the design doc.

For direct-execution items, skip steps 1 and 2 and run steps 3 through 5 against the design-doc item using separate fresh Implementer and Reviewer subagents.

### 1. Probe and draft spec (Spec Drafter subagent)

- Dispatch a fresh-context subagent to read the design doc, inspect target modules, and probe remaining increment assumptions via scratch probes outside the worktree.
- Instruct it to write `docs/specs/drafts/YYYY-MM-DD-<increment-name>.md` using the `spec-driven-development` draft spec template.
- Done when the draft spec is saved with grounded assumptions and no unresolved local choices, or a fundamental contradiction is escalated.

### 2. Probe and harden spec (Spec Prober subagent)

- Dispatch a fresh-context subagent to read the design doc, draft spec, and touched modules independently.
- Instruct it to verify boundary contracts, edge cases, and non-trivial claims via scratch probes outside the worktree, editing only the draft spec to fix defects.
- Done when the draft spec is hardened in place with verified contracts and tasks, or a fundamental architectural contradiction is escalated to the user.

### 3. Implement (Implementer subagent)

- Dispatch a fresh-context subagent to implement only the hardened draft spec scope, covering every executable acceptance criterion with falsifiable tests.
- Instruct it to pass the `AGENTS.md` verification suite while leaving the draft spec, design doc, and git state untouched.
- Done when the Implementer reports every acceptance criterion covered and the `AGENTS.md` verification suite passing.

### 4. Review and gate (Reviewer subagent)

- Dispatch a fresh-context subagent to run `review-implementation` against the draft spec and uncommitted diff, actively probing changed paths and edge cases against real code.
- Handle the verdict:
  - On `Changes required`: Re-dispatch a fresh Implementer with the draft spec and findings, then re-review with a fresh Reviewer; escalate after 2 failed cycles as a design smell.
  - On `Approve with flags`: Pause and escalate to the user when a `Flag` trades off architecture; pass otherwise, noting waived items for the final report.
  - On `Approve`: Pass to step 5; `Minor` findings do not block advancement.
- Done when no `Blocker` or architectural `Flag` remains unresolved.

### 5. Checkpoint and advance (Orchestrator)

- Fold any lasting architectural, schema, DSL, or API changes from this increment into `docs/architecture.md`, and re-run doc or format checks when it changes.
- Delete the finished increment's draft spec from `docs/specs/drafts/`.
- Stage only this increment's code, test, and `docs/architecture.md` paths explicitly rather than running `git add -A`, leaving any untracked design doc unstaged.
- Create a local Conventional Commit per `AGENTS.md`, then advance to the next increment.
- Done when the increment is committed locally and `git status` is clean aside from any untracked design doc.

## Final report

- After the last increment commits, report landed commit hashes, any waived `Minor` or non-architectural `Flag` notes, and final `git status`.
- Leave any untracked design doc untouched for the user to archive or delete.
