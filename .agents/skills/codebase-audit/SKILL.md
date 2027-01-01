---
name: codebase-audit
description: >-
  Manual-only multi-subagent codebase audit writing verified issue reports and a phased fix plan to `docs/issues/`.
  Invoke explicitly (`/codebase-audit`) to probe an existing repository for bugs, code quality issues,
  architecture smells, and test gaps; do not use for feature design (`feature-design`),
  implementation loops (`autonomous-sdd`), or diff reviews (`review-implementation`).
disable-model-invocation: true
---

# Codebase Audit Workflow

## Core rules

- Focus on existing code correctness, maintainability, architecture, and tests rather than new features or style churn.
- Keep tracked source files, tests, and git state untouched; write only assigned reports and the fix plan under `docs/issues/`.
- Verify every candidate against real code via probes run outside the worktree, leaving no scratch files in the repository.
- Drop speculative findings lacking a reproduced failure, executed probe, or concrete code trace; log vetted non-issues under `Probed & Dismissed`.
- Recommend the minimal origin-level fix per `AGENTS.md`; when no clean fix exists without an `AGENTS.md` architectural trade-off (for example, an upstream bug or invariant conflict), document the constraint and options instead of recommending a silent workaround.

## Workflow

### 1. Establish baseline and scope (Orchestrator)

- Read `docs/architecture.md` when present to load repository boundaries, domain invariants, and any extra verification gates.
- Run the applicable `AGENTS.md` verification suite once so subagents share baseline output without racing on builds or tests.
- Restrict all subagents to user-named paths when specified; otherwise audit the whole repository.

### 2. Fan out lens subagents (Orchestrator)

- Dispatch four parallel fresh-context subagents in the same workspace, one per lens below, passing scope, baseline output, and target path `docs/issues/YYYY-MM-DD-<lens>.md`.
- Instruct each subagent to follow `Core rules`, stay within its lens, and write its report using `Report template`.
- When a lens finds no actionable issues, write a brief report logging what was probed and dismissed.
- Done when all four lens reports exist under `docs/issues/`.

### 3. Synthesize and plan fixes (Orchestrator)

- Check `git status --porcelain -uall` to confirm subagents touched nothing outside `docs/issues/` and left no scratch files in the repository.
- Read all four reports and group related findings by shared root cause.
- When verified findings warrant changes, write `docs/issues/YYYY-MM-DD-fix-plan.md` organizing root-cause fixes and mapped findings into ordered, independently verifiable phases.
- Record design and sequencing rationale aligned with `AGENTS.md` and `docs/architecture.md`, listing prerequisites between phases.
- Separate findings that hit an `AGENTS.md` architectural trade-off into a user-decision section of the fix plan (with constraint, probe evidence, and options) instead of queuing them as routine phases.
- Summarize report paths, fix plan path, planned phases, and user-decision trade-offs in chat, leaving `docs/issues/` uncommitted for user triage.

## Audit lenses

- `bugs`: Correctness bugs, edge-case crashes, data corruption, concurrency or lifecycle races, and invariant breaches; prove with exact inputs and observed failure output.
- `code-quality`: Duplicated domain logic, fragile error paths, silent fallbacks, dead code, and local `AGENTS.md` violations; probe whether cleanup preserves existing behavior.
- `architecture`: Leaky module boundaries, inverted dependencies, parallel sources of truth, mismatched IR or wire contracts, and workaround seams; probe boundary inputs for coupling or breakage.
- `tests`: Weak assertions that survive broken logic, untested failure or boundary paths, brittle mocks, and unverified invariants; probe untested inputs for missed failure modes.

## Report template

```markdown
# Codebase Audit: <Lens> (<YYYY-MM-DD>)

Scope: `<repo or target paths>`

## Summary

- Findings: `<N>` high, `<N>` medium, `<N>` low
- Inspected: `<Modules or areas covered>`

## Findings

### [High | Medium | Low] <Imperative issue title>

- Location: `<path:lines>`
- Problem: `<Concrete defect, smell, or test gap>`
- Probe evidence: `<Exact reproducer, probe command or input, and observed output>`
- Behavior impact: `<Whether the proposed fix preserves existing behavior or alters callers and contracts>`
- Minimal clean fix: `<Smallest architecturally sound fix at the origin, or architectural trade-off options when no clean fix exists>`

## Probed & Dismissed

- `<path or topic>`: `<Verified sound or declined reason>`
```
