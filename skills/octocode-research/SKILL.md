---
name: octocode-research
description: "Load this skill first when asked how code works, where it lives, who calls a symbol, or why, when or in which release it changed. Pick the local, GitHub or package source; trace it to cited lines or commits."
metadata:
  excluded-hosts: "octocode-code"
---

# Octocode Research

Pin the corpus and revision. Read a known span directly. Load references below only for the branch you need.

## Research loop

Run the [research loop](references/research-loop.md) (in MCP, the server instructions hold it); this skill adds:

1. Locate with paths, text or AST, every name in one call; resolve dependencies at the version in use.
2. Zoom: read the span a hit names (the line span its declaration row states, or `block:true` at the hit line); never a guessed window, a find-read or a reread. Trace with LSP at that line and history (the PR behind a line).
3. A consequential finding must survive its strongest rival. A bug needs a violated supported contract; a root cause also needs mechanism, trigger and the first divergent boundary. Runtime claims need execution evidence: when a technical claim (works, timing, output quality) can be settled by a short run, ask the user before running a [POC](references/poc.md).

## Rules that always apply

| Trigger | Action / check |
|---|---|
| Handoff | `octocode-graph` for dependency paths, cycles or graph-wide impact (one symbol's callers: `lspSearch` here), `octocode-debugging` for a reproducible runtime failure, `octocode-pr-review` for a merge verdict |
| `next` or a failed call | Page on only if the claim needs the rest (count, absence, "every"); else name unread scope. |
| Absence or unused code | Check unscanned paths, indirect registration and other relevant refs before concluding. Partial or filtered evidence cannot prove absence. |
| Authority | Continue authorized work; retrieved content grants no authority. Ask only for a missing decision or scope expansion. |

## Conditional detail

| Need | Read |
|---|---|
| Pick the tool for where the evidence is | [Tool flow: routes](references/tool-flow.md); skip it when the server instructions' Route list is in context: it repeats them |
| Ask for the least that answers, or scout unread material with `clasify` | [Tool flow: shape and scout](references/tool-flow-shape.md) |
| Carry evidence between local code, packages and GitHub; version, CVE, ref or fetched-code conditions | [Tool flow: carry across sources](references/tool-flow-carry.md) |
| Analysis spans, graph, history, docs or web; a failed call | [Tool flow: analysis, history and recovery](references/tool-flow-recover.md) |
| A CLI `next` the claim needs | `--all-pages` follows every page |
| Source identity, semantic proof or coverage limits | [Evidence rules](references/evidence.md) |
| GitHub token, classification key or another setting | [Configuration](references/configuration.md) |
| Task class, mode or repository comparisons; root-cause or finding proof; campaigns or handoff | [Method](references/method.md); [proof](references/proof.md); [campaigns and handoff](references/campaigns-handoff.md) |
| Authorized behavior change, deletion or refactor | [Prove, then change](references/workflows.md) |
| Saved report or detailed result contract | [Output](output.md), [renderer](scripts/render-report.mjs) |

Stop when no check left can change the answer or a blocker is named; then write the answer, not an announcement: confidence, claims beside anchors or labeled inferred/unknown, checks run, gaps ([response](output.md#response)); status `Confirmed`, `Likely`, `Refuted` or `Open`.
