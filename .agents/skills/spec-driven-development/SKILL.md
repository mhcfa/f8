---
name: spec-driven-development
description: >-
  Tri-agent spec-driven development workflow.
  Use for external or durable contract changes (published APIs, CLI interfaces, wire/file schemas, core AST/IR/DSL, architectural layering),
  competing architectural trade-offs, or multi-increment work;
  do not use for single-increment fixes, doc/skill updates, or contained refactors of internal/unpublished workspace symbols.
---

# Spec-Driven Development Workflow

## Workflow

### 1. Explore & align (Lead)

- Inspect `git log` when changing established ownership or layering so prior rationale is a known constraint.
- Pre-design probing: Verify uncertain load-bearing assumptions via a minimal scratch probe outside the worktree;
- Surface structurally distinct design options with explicit trade-offs.
- Scope the design to minimal independently verification increments. Split to several specs if the design feels too large.
- Done when load-bearing assumptions are verified or accepted as risks, and ambiguities, invariants, and design shape are resolved with the user.

### 2. Specify (Lead)

- Create one draft spec per independently verifiable increment at `docs/specs/drafts/YYYY-MM-DD-<feature-name>.md` using the template below.
- Done when the user approves the spec before step 3.

### 3. Implement (Implementer Subagent)

- Dispatch a fresh-context subagent in the same workspace to implement only the draft spec scope,
- Cover every executable acceptance criterion with falsifiable tests.
- Leave the spec file and git commits untouched.
- Done when the subagent reports all acceptance criteria covered and the `AGENTS.md` verification suite passing.

### 4. Review (Reviewer Subagent)

- Dispatch a fresh-context subagent in the same workspace to run `review-implementation` against the draft spec and uncommitted diff.
- On `Changes required`, re-dispatch Implementer with findings and re-review with a fresh Reviewer; escalate to the user after 2 failed cycles.
- On `Approve with flags`, resolve each `Flag` (or escalate to the user when it affects scope, public API, or architecture) before step 5.
- Done when the verdict has no unresolved `Blocker` or `Flag` findings.

### 5. Fold durable docs (Lead)

- Reconcile lasting architectural, schema, DSL, or API changes into `docs/architecture.md`.
- Keep the active draft spec during review, leave changes uncommitted for user review, and delete the finished draft spec when preparing the commit.
- Done when `docs/architecture.md` reflects all lasting changes from the diff (or none apply).

## Draft spec template

```markdown
# <Short Title>

## Problem & Scope

- Problem: Core limitation, defect, or missing capability.
- In-scope: Concrete deliverables and behavioral changes.
- Out-of-scope: Deferred capabilities and deliberately avoided patterns.

## Design & Contracts

- Decisions & rationale: Chosen architecture, module boundary, or data structure and why.
- Invariants: Domain invariants, boundary contracts, and guarantees preserved.
- Data contracts: Compact type signatures or schemas for new/modified AST/IR nodes, traits, or public CLI/API contracts (omit if none).

## Acceptance Criteria

- Scenario 1: <Behavior / Error Case>
  - Given <precondition> / When <action> / Then <expected outcome>

## Tasks

1. <Vertical slice title>: Covering tests, implementation details, and affected file paths.
```
