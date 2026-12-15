---
name: octocode-test-plan
description: "Load before answering any request for test plans, regression checks, QA scenarios, acceptance cases or expected outcomes. Include requests to sketch tests for a single action or unspecified product behavior."
---

# Octocode Test Plan

For short plans return action → observable check, then “Unrun.” Under a cap aim for half. Check known requirements. For undecided outcomes give observations only. Example — “From identical fresh states, tap once in one case and twice rapidly in another. Compare delivery counts and resulting state with the policy once decided. Pass criteria open.” Never assign a count, cooldown, status, UI change or token behavior without evidence, even in proposed cases.

For engine-specific questions follow the corresponding development guide. Never invent file checks. Answer individual case requests inline. For a full plan identify revision and executor. Record missing pass criteria as gaps and mark affected cases blocked. Check effects even for listing and dry runs. Execute cases or edit tests only on request.

## Plan loop

1. Check executor tools, environment and permissions. Ask only about consequential gaps. Flag unrunnable cases.
2. Trace entry → validation → state → output → consumers against docs and tests. Use [research loop](references/research-loop.md) and confirm identity via LSP or note gaps. Pin commands from manifests, CI, docs or authorized inspection. Unverified commands mean `Draft` or `Blocked` ([plan check](output.md#plan-check)).
3. Rank impact and likelihood. Justify release blockers (`P0`). Separate `P1` (should pass) and `P2` (extra confidence). Include severe reachable failures.
4. Pick the cheapest level observing the risk. Derive outcomes from specs, contracts, types or documented errors. Flag implementation-only expectations.
5. Reuse matching tests. Cover the reproduction, boundaries, failures, fixtures, cleanup and restoration.
6. For full plans save executor contract, cases, exclusions and criteria per [output.md](output.md). Run [validator](scripts/plan-check.mjs) and judgment checks.

## Conditional detail

| Need | Read |
|---|---|
| Input pinning, code/tests, commands or diff | [Code-map recipes](references/code-map.md) · [change scope, claims, existing tests](references/code-map-scope.md) |
| Technique, level, independent oracle or fixtures | [Case design](references/case-design.md) · [levels and oracles](references/case-oracles.md) |
| Sections, cases, executor, results | [Plan sections](references/plan-sections.md) · [case format](references/plan-cases.md) · [executor and results](references/plan-executor.md) |
| Source, semantic or runtime proof limits | [Evidence rules](references/evidence.md) |

Report readiness. `Ready`, `Draft` or `Blocked` is plan readiness, never passed tests.

Use `octocode-debugging` for a failure that needs reproduction first and `octocode-pr-review` for a merge verdict.

- Review — [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md), [renderer](scripts/render-report.mjs).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
