---
name: feature-design
description: >-
  Manual-only interactive co-design workflow producing a concept-level design doc and increment plan in `docs/design/`.
  Invoke explicitly (`/feature-design`) to probe load-bearing assumptions, check architectural fit,
  and plan increments for `autonomous-sdd`; do not use for autonomous implementation (`autonomous-sdd`),
  codebase audits (`codebase-audit`), or diff reviews (`review-implementation`).
disable-model-invocation: true
---

# Feature Design Workflow

## Core rules

- Keep the design at the concept and architecture level; leave exact type signatures, edge-case details, and verification specs to per-increment specs in `autonomous-sdd`.
- Keep tracked source files, tests, and git state untouched; write only the untracked design doc under `docs/design/`.
- Inspect `docs/architecture.md` and `git log` when changing established ownership or layering so prior rationale stays a known constraint.
- Verify uncertain load-bearing assumptions against real code or minimal external scratch probes, leaving the repository clean.
- Resolve `AGENTS.md` `Architectural trade-offs` and open architectural questions with the user before writing the doc; record deferred items as non-goals and any user-approved concession explicitly under `Accepted trade-offs`.

## Workflow

### 1. Explore and align

- Trace affected modules, ownership boundaries, and invariants to check whether the concept fits the existing architecture cleanly.
- Present 2–3 structurally distinct options with explicit trade-offs whenever architecture, boundaries, or ownership are non-obvious.
- Recommend one option grounded in `AGENTS.md` principles and confirm the direction, non-goals, accepted risks, and any accepted trade-offs with the user.
- Done when load-bearing assumptions are verified or accepted as risks and the architectural direction is agreed.

### 2. Plan increments

- Break the agreed design into minimal, independently shippable increments that leave the repository passing on every commit.
- Order foundational reshapes and core boundaries before dependent callers so risk retires early without future-increment scaffolding.
- Tag each increment as `full-spec` for architecture, boundary, or non-trivial behavior changes, or `direct-execution` for small, mechanical, unambiguous edits.

### 3. Write design doc

- Save the agreed plan to `docs/design/YYYY-MM-DD-<topic>.md` using `Design doc template`.
- Keep the doc concise and concept-level so `autonomous-sdd` has clear direction and increment boundaries while drafting detailed specs per increment.
- Leave the design doc untracked and stop for user review before invoking `/autonomous-sdd`.

## Design doc template

```markdown
# <Short Title>

## Goals & Non-Goals

- Goals: Conceptual outcomes the design must achieve.
- Non-goals: Deferred capabilities and explicitly avoided approaches.

## Architecture & Fit

- Design shape & rationale: Chosen approach, module ownership, architectural fit, and rejected alternatives.
- Invariants & boundaries: Domain invariants and cross-module boundaries preserved or reshaped.
- Probed assumptions & risks: Load-bearing probe findings and accepted risks.
- Accepted trade-offs: User-approved architectural concessions or workarounds, their bounded scope, and why no clean alternative exists (omit if none).

## Increments

### Increment 1: <Short Title>

- Mode: `<full-spec | direct-execution>`
- Goal & scope: What this slice achieves, affected areas, and exclusions.
- Sequencing & docs: Prerequisite increments, `docs/architecture.md` boundary updates, or repo-skill updates (omit if none).
```
