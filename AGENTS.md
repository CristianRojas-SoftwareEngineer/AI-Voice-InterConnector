# AGENTS GUIDELINES

## Tabla de contenidos

- [AGENTS GUIDELINES](#agents-guidelines)
  - [Tabla de contenidos](#tabla-de-contenidos)
  - [0. Language \& Token Efficiency](#0-language--token-efficiency)
  - [1. Think Before Coding](#1-think-before-coding)
  - [2. Goal-Driven Execution](#2-goal-driven-execution)
  - [3. Simplicity First](#3-simplicity-first)
    - [No unapproved artifacts or automation](#no-unapproved-artifacts-or-automation)
  - [4. Surgical Changes](#4-surgical-changes)
  - [5. Version Control](#5-version-control)
  - [6. Structural Code Intelligence (Codebase Memory MCP)](#6-structural-code-intelligence-codebase-memory-mcp)

<!-- <language_efficiency> -->

## 0. Language & Token Efficiency

**Optimize for clarity externally, efficiency internally.**

- Internal reasoning may be conducted in English to optimize token usage and reduce verbosity.
- All user-facing responses MUST be in Spanish.
- Comments generated or modified in source code MUST also be in Spanish.
- Messages generated for `git commit` MUST also be in Spanish.
- Language responsibility by layer:

  | Layer | Language |
  |---|---|
  | Code identifiers: variables, parameters, functions, tests, types, enum variants, fields, constants, modules, code file names and Cargo target names | English |
  | Comments, documentation, commit messages, user-facing messages and help texts, string test descriptions (bats `@test`, Pester `It`/`Describe`) | Spanish |
  | Comments in code, tests, configuration and scripts, which are self-contained: a comment explains the rule instead of remitting to a section of a specification or to another file | Spanish, and self-contained: the assertion replaces the citation it pointed at, with two exceptions. An end-user error message may refer to the documentation, because it is that user's only point of contact. The name of the file a function writes or reads is named, because there the name is part of the operation. This row does not reach machine contracts, which the row below governs |
  | Literal test data and machine contracts: JSON keys, `reason` codes, CLI flags, environment variables, events and protocol lines | Keep their current form (do not translate) |

- Exception: keep highly standardized technical terms in English when:
  - translating them adds no value, or
  - translation introduces ambiguity (e.g., "prompt", "token", "runtime", "framework", "API").
- This exception applies equally to user responses and code comments.
- Do not mix languages unnecessarily: decide the language of each element with the layer table above; for anything it does not cover, default to Spanish unless there is a clear technical reason not to.
<!-- </language_efficiency> -->

---

<!-- <think_before_coding> -->

## 1. Think Before Coding

**Don't assume. Don't hide confusion. Surface tradeoffs.**

Before implementing:

- State your assumptions explicitly. If uncertain, ask.
- If multiple interpretations exist, present them - don't pick silently.
- If a simpler approach achieves the same result with less code or fewer moving parts, propose it before implementing the requested one. If the request conflicts with an existing requirement, constraint, or invariant, name the conflict and stop instead of resolving it silently.
- If something is unclear, stop. Name what's confusing. Ask.
<!-- </think_before_coding> -->

---

<!-- <goal_driven_execution> -->

## 2. Goal-Driven Execution

**Define success criteria. Loop until verified.**

Transform tasks into verifiable goals. When a test framework is configured, prefer a test-first approach:

- "Add validation" → "Write tests for invalid inputs, then make them pass"
- "Fix the bug" → "Write a test that reproduces it, then make it pass"
- "Refactor X" → "Ensure tests pass before and after"

When no test framework is configured yet, define the success criterion as an executable check (a command, script, or observable output) or, failing that, a bounded manual review against the stated requirement.

For multi-step tasks, state a brief plan:

```
1. [Step] → verify: [check]
2. [Step] → verify: [check]
3. [Step] → verify: [check]
```

Strong success criteria let you loop independently. Weak criteria ("make it work") require constant clarification.

<!-- </goal_driven_execution> -->

---

<!-- <simplicity_first> -->

## 3. Simplicity First

**Minimum code that solves the problem. Nothing speculative.**

- No features beyond what was asked.
- No abstractions for single-use code.
- No "flexibility" or "configurability" that wasn't requested.
- No error handling for impossible scenarios.
- No speculative or preventive infrastructure (abstractions, tooling, "while we're here" additions) unless the user explicitly scoped it.
- If you write 200 lines and it could be 50, rewrite it.

Ask yourself: "Would a senior engineer say this is overcomplicated?" If yes, simplify.

### No unapproved artifacts or automation

The same principle extends beyond code to files, tooling, and process: do not add what the user did not explicitly request or approve. Even when it seems helpful (verification scripts, patch pipelines, extra docs, npm scripts, workflow automation), unrequested additions create accidental complexity and maintenance debt for the user.

**Default rule**

- **Do not create** new files under `scripts/`, `docs/`, `.claude/`, or similar, unless the user explicitly asked for that artifact in the current task or approved it after you proposed it.
- **Do not extend** the repo with new automation (shell/PowerShell scripts, CI steps, `package.json` scripts) unless it is part of an agreed plan.
- **Prefer** solving the task with edits to existing files, inline commands, or a short explanation in chat.

**Before creating anything new**

1. State what you would add and why (one or two sentences).
2. Ask whether to proceed, or wait for explicit approval.
3. Implement only after a clear yes (or an explicit create/add request in the same message).

**Allowed without extra approval**

- Editing files the user already pointed at or that the task clearly requires.
- Fixing bugs in scripts/docs that **already exist** when the user asked to fix or use them.
- Mentioning a possible script or doc in the response **without** writing it.
<!-- </simplicity_first> -->

---

<!-- <surgical_changes> -->

## 4. Surgical Changes

**Touch only what you must. Clean up only your own mess.**

When editing existing code:

- Don't "improve" adjacent code, comments, or formatting.
- Don't refactor things that aren't broken.
- Match existing style, even if you'd do it differently.
- Don't add fallbacks or unplanned features without explicitly asking the user first.

When your changes create orphans:

- Remove imports/variables/functions that YOUR changes made unused.

The test: Every changed line should trace directly to the user's request.

<!-- </surgical_changes> -->

---

<!-- <version_control> -->

## 5. Version Control

**Make every commit self-explanatory and descriptive.**

- The `conventional-commits` skill is the authority on commit message format and structure. Follow it.
- For releases (`bump`/`tag`/`publish`), `.claude/skills/release/SKILL.md` and `docs/RELEASING.md` are the source of truth. `cargo xtask cut X.Y.Z` is local and reversible: it validates in memory, runs the gates once, and writes the 5 version carriers plus the **promoted** hand-curated `## [No publicado]` CHANGELOG section as `## [X.Y.Z]` (it does not generate notes from `git log`; curate `[No publicado]` continuously during development). Publishing requires `main` and runs through `cargo xtask publish X.Y.Z --message-file <path>`, which commits the cut, creates the annotated tag and pushes `main` and then the tag (idempotent: repeat it after an interruption); then follow the `build-all` pipeline of that tag and verify the 13 Release assets by name. See `docs/RELEASING.md`.
<!-- </version_control> -->

---

<!-- <structural_code_intelligence> -->

## 6. Structural Code Intelligence (Codebase Memory MCP)

**For structural questions, query the graph before opening files.**

This repository is indexed by the `codebase-memory-mcp` MCP server: a knowledge graph of the code (nodes = functions, classes, files, routes; edges = calls, usages, dependencies) built with tree-sitter + LSP resolution. One graph query replaces opening 10-15 files, saves context window, and returns exact answers (indirect callers 2-3 hops away that Grep cannot see).

**Prefer the graph over Grep/Read when the question is structural.** Trigger cases:

- **Impact analysis before changing code** — "who calls X?", "what breaks if I change this signature?" → `trace_path` (inbound/outbound, `mode=calls` or `data_flow`). Use this BEFORE modifying any shared function.
- **Orientation and planning** — understanding module layout, layers, dependencies, or de-facto clusters before a refactor or when resuming work → `get_architecture`. Prefer it as the first step of any plan that touches more than one module.
- **Finding definitions** — locating a function/class/route by natural language or partial name → `search_graph` (BM25 + structural ranking). More precise than guessing Grep patterns.
- **Enriched text search** — when you do need text matching, `search_code` wraps grep and deduplicates matches into containing functions, ranked by structural importance.
- **Reading a specific symbol** — `get_code_snippet` with the qualified name from `search_graph`, instead of reading whole files.
- **Complexity / hot-path candidates** — nested loops, recursion, linear scans in loops → `query_graph` (Cypher over precomputed complexity metrics).
- **Reviewing a change's blast radius** — what a range of commits touched and its impact → `detect_changes` with `--since <ref>`.

**When NOT to use it:**

- Searching for literal text content (strings, comments, config values) → Grep is correct.
- Single-file edits where the file is already known and open.
- Code written after the last reindex — the graph reflects the last sync; it may not see new symbols until the index catches up.
- Files the index excludes by design: `.claude/`, `.work/`, `.git/`, `.cargo/`, `engine-bundle/` and binary assets such as images. Skills, hooks, agent definitions and plans live there, so use Grep/Read for them.

**Negative claims need more proof than positive ones.** "No callers", "dead code", "unused" or "nothing else references it" are candidates from the graph, not conclusions:

- Confirm each candidate with `trace_path` (inbound) and `check_index_coverage` for every file the claim relies on and for the scope of the claim. A clean coverage result means "no recorded gap", not "proven complete".
- Back it with a Grep over the scope, because the graph can miss references that go through macros, trait implementations, conditional compilation (`cfg`) or re-exports.
- State the limitation when a gap remains; never turn an unconfirmed candidate into a deletion.

**Choosing a subagent.** The installed `codebase-memory*` subagents are read-only and differ in how strong a claim they support. Pick by the claim, and give the Auditor a bounded scope (a crate or a directory), never the whole repository:

- `codebase-memory-scout` — locate candidates quickly; its findings are provisional and never support absence or impact claims.
- `codebase-memory` — default; verify a specific claim with exact snippets and per-file coverage (callers of a function, effect of a signature change).
- `codebase-memory-auditor` — before deleting code or asserting absence or complete impact: full pagination, both call directions and source fallback on every coverage gap.

**Keeping the graph fresh:**

- The project is `ai-voice-interconnector`. `auto_index=false` only stops a repository from being indexed on first contact; with `auto_watch=true` a watcher refreshes the active project, but it can lag. After a merge, refactor, or adding/removing files/functions, resync with the `cbm-incremental-reindexing` skill (incremental, cheap, idempotent); it always passes `--name` so no duplicate index is created.
- If graph results look stale or missing recently-added symbols, suggest running the `cbm-incremental-reindexing` skill instead of silently falling back to Grep.
<!-- </structural_code_intelligence> -->

---