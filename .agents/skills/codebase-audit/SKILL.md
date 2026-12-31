---
name: codebase-audit
description: >-
  Manual-only multi-subagent codebase audit writing verified issue reports to `docs/issues/`.
  Invoke explicitly (`/codebase-audit`) to probe an existing repository for bugs, code quality issues,
  architecture smells, and test gaps; do not use for feature design (`spec-driven-development`),
  implementation loops (`autonomous-sdd`), or diff reviews (`review-implementation`).
disable-model-invocation: true
---

# Codebase Audit Workflow

## Core rules

- Focus on improving existing code, maintainability, architecture, and tests rather than proposing new features or style churn.
- Keep tracked source files, tests, and git state untouched so parallel subagents never collide; write only each subagent's assigned report under `docs/issues/`.
- Verify every candidate with concrete probes run outside the worktree (such as the scratch directory) against real code, leaving no scratch files in the repository.
- Drop speculative findings lacking a reproduced failure, an executed behavior probe, or a concrete code trace, and log vetted non-issues under `Probed & Dismissed`.
- Recommend the minimal architecturally clean fix at the origin per `AGENTS.md`, avoiding heavy abstractions or sprawling guards for minor edge cases.
- When a serious defect genuinely has no smaller clean fix, recommend the larger refactor and explain why smaller patches fail.

## Workflow

### 1. Establish baseline and scope (Orchestrator)

- Read `AGENTS.md`, `docs/architecture.md`, and `.agents/skills/review-implementation/references/repo-checks.md` when present to load repository invariants and module boundaries.
- Run the applicable verification suite from `AGENTS.md` once so subagents share baseline failure output without racing on builds or tests.
- When the user names specific paths or modules, restrict every subagent to that scope; otherwise audit the whole repository.
- Done when baseline output, audit scope, and the four `docs/issues/YYYY-MM-DD-<lens>.md` paths are defined.

### 2. Fan out lens subagents (Orchestrator)

- Dispatch four parallel fresh-context subagents in the same workspace, one per lens below, passing the scope, baseline output, and target report path.
- Instruct each subagent to follow `Core rules`, stay within its lens, verify every candidate by probing, and write its report using `Report template`.
- When a lens yields no verified findings worth fixing, instruct the subagent to write a brief report listing what it probed and dismissed.
- Done when all four subagents finish and every assigned report exists under `docs/issues/`.

### 3. Synthesize and verify cleanliness (Orchestrator)

- Inspect `git status --porcelain -uall` to confirm subagents modified no files outside `docs/issues/` and left no scratch artifacts in the repository.
- Read all four reports and present a brief deduplicated summary in chat listing report paths, top findings, and issues flagged across multiple lenses.
- Leave the generated `docs/issues/` files uncommitted for the user to triage, commit, or delete.
- Done when working tree integrity is verified and the consolidated summary is reported to the user.

## Audit lenses

### `bugs` (`docs/issues/YYYY-MM-DD-bugs.md`)

- Target correctness bugs, edge-case crashes, data corruption, concurrency or lifecycle races, and violated `AGENTS.md` or `docs/architecture.md` invariants.
- Reproduce each bug against real code via an external scratch probe or targeted command, recording exact inputs and observed failure output.

### `code-quality` (`docs/issues/YYYY-MM-DD-code-quality.md`)

- Target duplicated domain logic, fragile error paths, silent fallbacks, dead code, and local `AGENTS.md` violations that hurt clarity or safety.
- Trace callers and contracts, then run external scratch probes against current code to verify whether a proposed cleanup would alter existing behavior.

### `architecture` (`docs/issues/YYYY-MM-DD-architecture.md`)

- Target leaky module boundaries, inverted dependencies, parallel sources of truth, mismatched data or IR contracts, and structural seams forcing workarounds.
- Trace cross-module callers and wire or schema assumptions, then probe boundary inputs externally to expose hidden coupling or breakage risks.

### `tests` (`docs/issues/YYYY-MM-DD-tests.md`)

- Target weak assertions that stay green when behavior breaks, untested failure or boundary paths, brittle mocks, and unverified invariants over line-coverage padding.
- Check assertion specificity against real code paths and run external scratch probes on untested inputs to demonstrate failure modes tests currently miss.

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
- Minimal clean fix: `<Smallest architecturally sound fix at the origin; explain if large>`

## Probed & Dismissed

- `<path or topic>`: `<Verified sound or declined reason>`
```
