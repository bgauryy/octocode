---
name: octocode-test-plan
description: "Write test plans, QA scenarios, regression checks or acceptance cases, even for one action with undecided outcomes."
metadata:
  labels: "test plans, QA scenarios, regression checks, acceptance cases"
  related-skills: "octocode-debugging octocode-pr-review"
---

# Octocode Test Plan

For short plans write “Unrun”, state setup once and pair each action with its observable check. Under a word limit skip headings and optional cases. For undecided policy compare identical starting states and leave pass criteria open. Never invent counts, timing, UI state or status codes.

For a full plan pin revision and executor. Mark cases blocked by missing criteria. Check effects even for listings and dry runs. Use the relevant development guide for engine-specific checks. Execute cases or edit tests only on request.

## Plan loop

1. Check executor tools, environment and permissions. Ask only about consequential gaps. Flag unrunnable cases.
2. Trace entry → validation → state → output → consumers against docs and tests. Use [research loop](references/research-loop.md) and confirm identity via LSP or note gaps. Pin commands from manifests, CI, docs or authorized inspection. Unverified commands mean `Draft` or `Blocked` ([plan check](output.md#plan-check)).
3. Rank impact and likelihood. Justify release blockers (`P0`). Separate `P1` (should pass) and `P2` (extra confidence). Include severe reachable failures.
4. Pick the cheapest level observing the risk. Derive outcomes from specs, contracts, types or documented errors. Flag implementation-only expectations.
5. For large suites, [scout with `clasify`](references/scout.md) for related cases. Verify the assertions before reusing tests. Cover the reproduction, boundaries, failures, fixtures, cleanup and restoration.
6. For full plans save executor contract, cases, exclusions and criteria per [output.md](output.md). Run [validator](scripts/plan-check.mjs) and judgment checks.

## Conditional detail

| Need | Read |
|---|---|
| Input pinning, code/tests, commands or diff | [Code-map recipes](references/code-map.md) · [change scope, claims, existing tests](references/code-map-scope.md) |
| Technique, level, independent oracle or fixtures | [Case design](references/case-design.md) · [levels and oracles](references/case-oracles.md) |
| Sections, cases, executor, results | [Plan sections](references/plan-sections.md) · [case format](references/plan-cases.md) · [executor and results](references/plan-executor.md) |
| Source, semantic or runtime proof limits | [Evidence rules](references/evidence.md) |

Report plan readiness as `Ready`, `Draft` or `Blocked`. Report actual execution separately.

Use `octocode-debugging` for a failure that needs reproduction first and `octocode-pr-review` for a merge verdict.

- Review — [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md), [renderer](scripts/render-report.mjs).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
