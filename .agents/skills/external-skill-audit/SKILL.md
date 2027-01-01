---
name: external-skill-audit
description: >-
  Manual-only multi-subagent audit for shipped package skills (`SKILL.md` and `references/`)
  writing verified reports and a phased fix plan to `docs/issues/`.
  Invoke explicitly (`/external-skill-audit <skill-path>`) to audit accuracy, objectivity,
  structure, and prose against the backing codebase; do not use for code audits (`codebase-audit`),
  editing workspace instructions (`skill-authoring`), or diff reviews (`review-implementation`).
disable-model-invocation: true
---

# External Skill Audit Workflow

## Core rules

- Audit shipped package skills (`SKILL.md` and `references/`) against their backing codebase rather than internal workspace instructions.
- Keep tracked source files, skill files, and git state untouched; write only assigned reports and the fix plan under `docs/issues/`.
- Verify every accuracy, objectivity, and packaging claim against live source code, type declarations, CLI `--help`, or tests, citing exact `<file:line>` proof.
- Drop unverified claims lacking code proof or direct text evidence; log vetted non-issues under `Probed & Dismissed`.
- Preserve factual precision when proposing deletions or rewrites; never drop exact error codes, boundary conditions, defaults, or indexing rules to save words.
- Treat an existing `## Recommended Conventions` section as user-owned: flag factual drift in cited APIs, thresholds, defaults, or diagnostics for minimal in-place updates, and propose deleting, softening, or rewriting its conventions only when explicitly requested.
- Separate judgment calls (non-contract conventions and preferences, public CLI `guide` topic changes, or packaging-contract impacts) into a user-decision section instead of queuing silent rewrites.

## Workflow

### 1. Establish scope and inventory (Orchestrator)

- Require an explicit target skill directory path containing `SKILL.md`; ask the user before proceeding when omitted or ambiguous.
- Read `docs/architecture.md` when present to load repository boundaries and package layout.
- Inventory `SKILL.md` and every file under `references/` with byte and line counts, then locate backing source code, type declarations, CLI entrypoints, and any `guide` or skill-bundling wiring.
- Derive `<skill>` from the target directory basename for report filenames.

### 2. Fan out lens subagents (Orchestrator)

- Dispatch four parallel fresh-context subagents in the same workspace, one per lens below, passing the skill inventory, backing-code entrypoints, and target path `docs/issues/YYYY-MM-DD-<skill>-<lens>.md`.
- Instruct each subagent to follow `Core rules`, stay within its lens, and write its report using `Report template`.
- When a lens finds no actionable issues, write a brief report logging what was checked and dismissed.
- Done when all four lens reports exist under `docs/issues/`.

### 3. Synthesize and plan fixes (Orchestrator)

- Check `git status --porcelain -uall` to confirm subagents touched nothing outside `docs/issues/` and left no scratch files in the repository.
- Read all four reports, reconcile cross-lens overlaps, and group findings by root cause.
- When verified findings warrant changes, write `docs/issues/YYYY-MM-DD-<skill>-fix-plan.md` ordering phases from truth to polish (accuracy and objectivity fixes -> cross-file and internal restructuring -> prose and conciseness cleanup) with explicit prerequisites.
- Separate public CLI or packaging impacts (such as `guide` topic splits or bundling updates) into a user-decision section with evidence and concrete options.
- List every non-contract objectivity finding in the user-decision section with backing evidence and an explicit recommendation: keep in `## Recommended Conventions`, reframe as objective mechanics, or remove.
- When recommending a new `## Recommended Conventions` section, suggest recording its user-owned rule in the target repo's `docs/architecture.md` so routine syncs preserve it.
- Summarize report paths, fix plan path, planned phases, packaging decisions, and every objectivity finding with explicit `## Recommended Conventions` recommendations in chat, leaving `docs/issues/` uncommitted for triage.

## Audit lenses

### `accuracy`

- Compare documented APIs, defaults, counts, error and diagnostic codes, CLI flags, exit codes, and edge-case behaviors against live source, type declarations, CLI `--help`, and tests.
- Flag factual drift, stale symbols, broken references, and contradictions between `SKILL.md` and `references/`.
- Flag unintended omissions of public contracts, error or diagnostic codes, non-obvious defaults, or pitfalls that types and `--help` do not express.
- Exclude intentional omissions of cheaply inspectable signatures or CLI option dumps when the skill directs readers to type declarations or `--help`.

### `objectivity`

Classify every normative rule (`must`, `never`, `prefer`, `avoid`, prescriptive workflows) against backing code and diagnostics:

- Tool-enforced contract: Rejected or mandated by compiler, runtime, schema, or validator; state as objective fact with the exact error or behavior, never as preference wording.
- Mechanical consequence: Permitted by the tool, yet affects output, diagnostics, or capabilities; anchor factual caveats to the mechanism and flag prescriptive authoring or warning-avoidance rules as `## Recommended Conventions` candidates.
- Convention or preference: Domain practice, workflow habit, or stylistic taste without hard tool enforcement; separate broadly useful conventions (candidates for `## Recommended Conventions`) from narrow, arbitrary, or tool-conflicting habits to remove or replace with objective mechanics.

### `structure`

- Prefer smaller, self-contained task-branch files under `references/` with crisp, unambiguous routing from `SKILL.md`.
- Flag monolithic references mixing unrelated tasks, overlapping scopes across files, or over-split files that force loading several files for one task.
- Trace downstream consumers of `references/` (such as CLI `guide` topics, skill bundlers, build scripts, and tests) and report coordinated updates required for any proposed split or rename.
- Check within-file heading hierarchy (`#` to `###` without skipped levels), single-place co-location per concept, cross-file duplication, and front-loaded applicability (`When X:`).

### `prose`

- Cut verbose phrasing, throat-clearing, repeated caveats, and cheaply inspectable API or CLI dumps while preserving every factual boundary, default, and error code.
- Align declarative specification entries with `AGENTS.md` internal-doc style: unbolded `Key: value` labels, one short sentence per bullet, clear headings, and compact tables for structured lookups.
- Keep procedural steps (`Workflow` and imperative checklists) in calm, direct imperative sentences per `skill-authoring`.
- Avoid nested bullet lists by promoting multi-point groups to `###` headings or tables, and strip bold `**Key:**` lead-ins, stacked parentheticals, and em-dashes.

## Report template

```markdown
# External Skill Audit: <Skill> / <Lens> (<YYYY-MM-DD>)

Scope: `<skill path>` (backing code: `<package or source paths>`)

## Summary

- Findings: `<N>` high, `<N>` medium, `<N>` low
- Inspected: `<Skill files and backing code areas covered>`

## Findings

### [High | Medium | Low] <Imperative issue title>

- Location: `<skill file:lines>`
- Evidence: `<Backing code file:line, CLI output, or quoted skill text>`
- Problem: `<Concrete drift, objectivity gap, structural issue, or prose defect>`
- Impact: `<How this misleads agents, bloats context, or affects CLI/packaging>`
- Recommended fix: `<Minimal clean edit preserving factual precision, or user-decision options>`

## Probed & Dismissed

- `<file or claim>`: `<Verified accurate, justified mechanical consequence, user-owned convention, or declined reason>`
```
