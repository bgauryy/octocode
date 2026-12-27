---
name: octocode-rfc-generator
description: "Draft or review an RFC, design proposal, migration plan or rollback plan, including individual sections."
metadata:
  labels: "RFC, design proposal, migration plan, rollback plan"
  related-skills: "octocode-brainstorming octocode-consensus octocode-engineer octocode-workflows"
---

# Octocode RFC Generator

- **Excerpt.** Return only the requested section. Derive non-goals from scope. For rollback name an observable trigger, pause affected writes, verify compatibility before reverting and check recovered data. Never assume flags, thresholds or retained versions.
- **Review.** Use a supplied summary for narrow questions. For project reviews check the RFC against current code. Report findings, blockers and known owners.
- **Draft or revise.** Use the [artifact structure](output.md). Keep open choices distinct from settled decisions. A proposal does not authorize implementation.

## Work loop

1. Trace a critical flow and verify modules, layers and contracts. For ownership trade-offs use `octocode-engineer` if installed.
2. Compare goals, constraints and objections. Cite decisive evidence and reversal conditions. Use an authorized [POC](references/poc.md) when decisive. Ask only about blocking decisions or authority.
3. Trace flows to acceptance. Plan a thin working slice, dependencies, compatibility, rollout, rollback and downstream risks.
4. Run [tracer](scripts/rfc-trace.mjs) for project RFCs via `node <skill-folder>/scripts/rfc-trace.mjs <RFC.md>` ([trace rules](references/trace.md)). Verify the goal. Report blockers and next check. Name an owner and trigger for deferrals.

For credentials consult [configuration](references/configuration.md).

| Need | Read or run |
|---|---|
| Completeness and readiness | [Checklist](references/checklist.md) or [questions](references/questions.md) |
| Wire protocol or IETF Internet-Draft | [Protocol and publication checks](references/protocol-spec.md) |
| Flow, diagram, graph or chart | [Diagrams](references/diagrams.md), then [drawing rules](references/diagram-drawing.md) |
| Unresolved claims or disagreements | [Workflow](references/workflow.md) and optional [`clasify` scout](references/scout.md) for competing evidence |
| Locate an RFC or render accepted HTML | [Report commands](references/report-output.md#render-and-retrieve), [renderer](scripts/render-report.mjs) |

For authored project RFCs follow [saved report rules](output.md#saved-report). Report decision, impact, risks and path. Keep `status: Proposed` until the owner accepts.

- Review — [evidence](references/evidence.md), [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [rendering](references/report-render.md).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
