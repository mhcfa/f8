---
name: skill-authoring
description: >-
  Authoring and pruning agent instructions.
  Use when creating, editing, or auditing a SKILL.md, references/ checklist, or AGENTS.md.
---

# Skill Authoring Guide

Applies to `SKILL.md`, `references/` checklists, `AGENTS.md`, and other agent-consumed docs.

## Principles

- Write for a capable reader and omit anything the agent already does correctly by default, because every line competes for attention.
- State the reason behind each rule so it generalizes to unlisted cases rather than getting applied literally or over-applied.
- Keep each idea in one place so rules cannot drift, co-locating a concept's definition, rules, and caveats under one heading.
- Enforce mechanical invariants (syntax, banned APIs, formatting, schema checks) via types, lints, tests, or scripts, reserving prose for judgment calls.

## Content selection

Include only for a real workspace contract or an observed failure mode, not speculative "just in case" hedging:

- Workspace contracts: paths, data boundaries, file layouts, CLI invocations, and public APIs.
- Non-obvious pitfalls: errors that are silent, plausible-looking, and costly.
- Corrections to model priors: places where default habits pull the wrong way.
- Judgment frameworks: how to decide, prioritize, or trade off, stated as reasoning rather than ceremony.

Exclude:

- General programming or domain textbook knowledge.
- Facts the agent can cheaply inspect from the environment (`pyproject.toml`, `package.json`, CLI `--help`, directory layout); document only unwritten conventions, rationale, gotchas, or expensive lookups.
- Content owned by `AGENTS.md` or another skill; reference it by name instead.
- Exhaustive example lists; a few representative cases convey the pattern.

## Explicit rules vs. principles

Default to principles. Make a rule explicit (`Never` / `Must`) only when at least one holds:

| Condition                                 | Example                                                  |
| :---------------------------------------- | :------------------------------------------------------- |
| Workspace contract the agent cannot infer | Run verification suite from `AGENTS.md` before finishing |
| Failure is silent and costly              | Exhaustive enum match without `_ =>` wildcard arms       |
| Model instinct is reliably wrong          | Fix defects at origin; never patch symptoms downstream   |
| Pre-commitment is the point               | Get spec approval before dispatching Implementer         |

Rules degrade performance when they:

- Impose arbitrary numeric thresholds that are context-dependent. Give them as examples (`e.g. 5–10%`), not gates, unless the number is a hard contract.
- Read as mandatory ceremony for every case. Mark illustrative lists (`for example`).
- Use absolutes that are sometimes wrong. One false `Never` teaches the agent to distrust the rest.

## Structure, pointers & steps

### Context pointers & progressive disclosure

- Add an auto-triggered skill only when independent discovery earns the per-turn cost of its `description` or `AGENTS.md` pointer; prefer manual-only invocation where supported.
- Treat missed loads as a pointer-wording bug before inlining content, because pointer wording governs whether the agent loads the target file.
- Front-load the distinguishing concept in each pointer, list one trigger per distinct branch, drop body summaries, and add a negative boundary (`do not use for...`) where adjacent skills could collide.
- Inline only what every run needs, and move branch-specific guidance into separate reference files cited by backticked path (e.g., `references/repo-checks.md`, `docs/architecture.md`).

### Scannable layout & atomic bullets

- Keep each leaf bullet to one concise idea (~15–25 words, 1–2 short sentences) without stacked parentheticals, slash-clusters, or em-dash chains.
- Front-load applicability conditions (`When X:`, `On multi-page reports:`) so irrelevant branches can be skipped at the opening clause rather than discovered late.
- Use `###` headings for multi-rule concepts (`####` only when `###` is already taken; avoid `#####`) or 2-level sub-bullets for small 2–3 clause groups.
- Reserve Markdown tables for short cells of a few words; use `###` headings or 2-level bullets when cells need full sentences or caveats so formatters avoid padded wide rows.

### Workflow steps & completion criteria

- End each procedural step on a checkable, demanding completion bound (e.g., "map every acceptance criterion to code and covering test" over "review the diff") so later steps do not invite rushing.
- When rushing persists after sharpening the completion bound, split the workflow across a real context boundary such as a subagent handoff.

## Wording & pruning

- Write direct, complete imperative sentences (`Verb + target + brief reason`) for rules and workflow steps rather than telegraphic `Key: value` fragments.
- Reserve `Key: value` for concrete lookup lists (such as `path: role` maps) and structured templates, while keeping `AGENTS.md` backticked-path and no-LaTeX hygiene.
- Avoid stacked intensifiers (`strictly`, `mandatory`, `aggressively`), em-dashes, and nested parentheses whose cadence bleeds into generated prose.
- Prefer plain, established domain terms over mnemonics, backronyms, or repeated multi-word paraphrases.
- State target behavior positively instead of steering by bare prohibition; when a `Never` guardrail is required, pair it with the positive alternative.
- When folding feedback or edge cases into an instruction, split overgrown bullets into sub-bullets or a `###` group rather than grafting parenthetical, semicolon, or em-dash caveats.
- Generalize the underlying principle when editing and cap `e.g.` examples at 2–3 representative items, replacing weaker examples rather than growing lists.

## Review check

Before finishing an instruction update, confirm:

- Every explicit rule meets a condition in the rules table, pairs any `Never` with a positive target, and traces to a workspace contract or observed failure mode.
- No prose rule (new or existing) enforces a mechanical invariant better handled by a type, lint, test, or script.
- No idea is duplicated or scattered; no content mirrors `AGENTS.md`, a sibling skill, or cheap repo lookups.
- Context pointers (frontmatter `description` and doc/reference links) name distinct branches without echoing body content and hold up against positive and near-miss prompts.
- Every workflow step ends on a checkable completion criterion; cross-references to files, commands, and sibling skills resolve cleanly.
- Rules and steps use calm imperative sentences (reserving `Key: value` for lookup lists or templates), condition-first guards, and atomic leaf bullets (~15–25 words).
- Prose stays free of stapled parentheticals, em-dashes, wide prose-filled tables, over-nested headings, and example lists beyond 2–3 items.
