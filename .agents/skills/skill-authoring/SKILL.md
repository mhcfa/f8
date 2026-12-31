---
name: skill-authoring
description: >-
  Authoring and pruning agent instructions.
  Use when creating, editing, or auditing a SKILL.md, references/ checklist, or AGENTS.md;
  do not use for code review (`review-implementation`) or reader-facing product docs.
---

# Skill Authoring Guide

Applies to `SKILL.md`, `references/` checklists, `AGENTS.md`, and other agent-consumed docs.

## Principles

- Write for a capable reader and omit default model behaviors, because every line competes for attention.
- State the reason behind each rule so it generalizes to unlisted cases instead of getting applied literally.
- Define each idea in one place, co-locating its definition, rules, and caveats under one heading.
- Enforce mechanical invariants (syntax, banned APIs, formatting, schema checks) via types, lints, tests, or scripts rather than prose.

## Content selection

Include only real workspace contracts or observed failure modes:

- Workspace contracts: paths, data boundaries, file layouts, CLI invocations, and public APIs.
- Non-obvious pitfalls: silent, plausible-looking, costly errors.
- Corrections to model priors: places where default habits pull the wrong way.
- Judgment frameworks: reasoning for trade-offs and prioritization rather than ceremony.

Exclude:

- General programming or textbook knowledge.
- Cheaply inspectable facts (`pyproject.toml`, CLI `--help`, directory layout); document only unwritten conventions, rationale, or gotchas.
- Content owned by `AGENTS.md` or another skill; reference it by name instead.
- Exhaustive example lists; cap `e.g.` lists at 2–3 representative items and replace weaker examples rather than growing lists.

## Explicit rules vs. principles

Default to principles. Make a rule explicit (`Never` or `Must`) only when at least one holds:

| Condition                                 | Example                                                   |
| :---------------------------------------- | :-------------------------------------------------------- |
| Workspace contract the agent cannot infer | Run verification suite from `AGENTS.md` before finishing  |
| Failure is silent and costly              | Never mask parse or lookup failures with silent fallbacks |
| Model instinct is reliably wrong          | Fix defects at origin; never patch symptoms downstream    |
| Pre-commitment is the point               | Agree on the design doc before running autonomous-sdd     |

Avoid rules that degrade performance:

- Give context-dependent thresholds as examples (`e.g. 5–10%`) rather than hard gates unless the number is a real contract.
- Mark illustrative lists (`for example`) so they do not read as mandatory ceremony.
- Avoid absolutes that are sometimes wrong, because one false `Never` undermines trust in the rest.

## Structure & progressive disclosure

### Context pointers

- Add an auto-triggered skill only when independent discovery earns its per-turn `description` cost; prefer `disable-model-invocation: true` otherwise.
- Fix missed loads by sharpening pointer wording before inlining content.
- Front-load the distinguishing concept, list each trigger branch without echoing body text, and add a `do not use for...` boundary where adjacent skills could collide.
- Inline only always-needed guidance; move branch-specific checklists to backticked reference files (e.g., `references/repo-checks.md`, `docs/architecture.md`).

### Scannable layout

- Keep leaf bullets to one idea (~15–25 words) without stacked parentheticals, slash-clusters, or em-dashes.
- Split overgrown bullets into sub-bullets or a `###` group instead of grafting caveats.
- Front-load applicability conditions (`When X:`) so irrelevant branches can be skipped immediately.
- Use `###` headings for multi-rule groups (`####` only inside `###`) and reserve Markdown tables for short cells rather than wide prose rows.

### Workflow steps & gates

- Write procedural steps with concrete deliverables (e.g., "map every acceptance criterion to code and covering test" over "review the diff").
- Add `Done when` only for an unstated gate (such as user approval or a loop exit), never to summarize bullets above it.
- Split across a real context boundary (such as a subagent handoff) if rushing persists after sharpening the step.

## Wording & pruning

- Write calm, direct imperative sentences (`Verb + target + brief reason`) for rules and steps; reserve `Key: value` for lookup maps and structured templates.
- Avoid stacked intensifiers (`strictly`, `mandatory`), mnemonics, or repeated paraphrases; prefer plain domain terms.
- State target behavior positively; pair any required `Never` guardrail with its positive alternative.
- Generalize the underlying principle when folding feedback instead of appending case-specific patches.

## Final check

Before finishing an instruction edit, verify:

- Every cross-reference to files, commands, and sibling skills resolves cleanly, with no duplication of `AGENTS.md` or another skill.
- Frontmatter `description` triggers on positive prompts and rejects near-miss prompts.
- No prose rule duplicates a mechanical check enforced by types, lints, tests, or scripts.
