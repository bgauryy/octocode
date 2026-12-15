---
name: octocode-rfc-generator
description: "Load first to write or review an RFC, migration plan or design proposal, even a single paragraph. Covers goals, non-goals, compatibility, rollout, backout and rollback."
---

# Octocode RFC Generator

For one section return only that paragraph. Under a cap aim for two brief sentences. Limit non-goals to exclusions entailed by the stated scope. Omit unrelated exclusions. For rollback use an observable trigger, pause affected writes, verify backward compatibility before reverting and check recovered data. Never assume flags, retained versions or thresholds.

Use supplied summaries for narrow reviews. Name the decision, blockers and known owners. Ask only for decisive gaps.

- **Review** an existing RFC against current code and return findings.
- **Plan** settled decisions as requested. Keep open choices and plan together. Use `octocode-brainstorming` for alternatives.
- **Draft or revise** a project RFC using the [artifact structure](output.md). Implementation requires separate authorization.

## Work loop

1. Trace a critical flow and verify modules, layers and contracts. Use `octocode-engineer` for ownership trade-offs.
2. Compare goals, constraints and objections. Cite decisive evidence and reversal conditions. Use an authorized [POC](references/poc.md) when decisive. Ask only for missing authority.
3. Trace flows to acceptance. Plan a thin working slice, dependencies, compatibility, rollout, rollback and downstream risks.
4. Run [tracer](scripts/rfc-trace.mjs) for project RFCs via `node <skill-folder>/scripts/rfc-trace.mjs <RFC.md>` ([trace rules](references/trace.md)). Verify the goal. Report blockers and next check. Name an owner and trigger for deferrals.

For credentials consult [configuration](references/configuration.md).

| Need | Read or run |
|---|---|
| Completeness and readiness | [Checklist](references/checklist.md) or [questions](references/questions.md) |
| Wire protocol or IETF Internet-Draft | [Protocol and publication checks](references/protocol-spec.md) |
| Flow, diagram, graph or chart | [Diagrams](references/diagrams.md), then [drawing rules](references/diagram-drawing.md) |
| Unresolved claims or disagreements | [Workflow](references/workflow.md) and optional `clasify` review |
| Locate an RFC or render accepted HTML | [Report commands](references/report-output.md#render-and-retrieve), [renderer](scripts/render-report.mjs) |

Save an authored project RFC and reply per the [saved report rules](output.md#saved-report): decision, expected effect, risks and document path. Keep `status: Proposed` until the owner accepts.

- Review — [evidence](references/evidence.md), [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [rendering](references/report-render.md).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
