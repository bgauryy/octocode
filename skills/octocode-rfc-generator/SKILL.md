---
name: octocode-rfc-generator
description: "Load this skill first when asked to write, revise or review an RFC, design proposal or migration plan. Weigh alternatives, record each decision and trace it to tasks, checks and rollout."
---

# Octocode RFC Generator

Identify the decision and owner. Ask about missing context when it could change the recommendation. Record unresolved decisions as blocking questions with an owner or mark ownership unknown.

- **Review** an existing RFC against current code and return findings.
- **Plan** a settled decision as requested. For an open decision, keep the proposal and plan in one RFC. Use `octocode-brainstorming` when you need evidence for alternatives.
- **Draft or revise** a project RFC using the [artifact structure](output.md). Implementation requires separate authorization.

## Work loop

1. Trace a critical user or caller flow from its entry point to the observed result. Verify the current modules, layers and contracts in source. Use `octocode-engineer` when available to understand ownership, dependencies or trade-offs that could change the design.
2. Compare viable alternatives against goals, constraints and the strongest objection. Cite deciding evidence and say what would reverse the choice. Ask before running a [POC](references/poc.md) when a short experiment could settle it.
3. Follow each critical flow through the proposed design to its acceptance check. Plan the thinnest end-to-end slice first, then dependencies, compatibility, rollout and rollback. For risky changes, trace what a failure would expose downstream.
4. For project RFCs, run `node <skill-folder>/scripts/rfc-trace.mjs <RFC.md>` with the [trace rules](references/trace.md). Check that the observed outcome proves the goal even if a proxy metric improves. Report blockers with the next deciding check. Defer execution details only with an owner and a trigger.

## Conditional detail

| Need | Read or run |
|---|---|
| Completeness, planning features and tasks; tracing them; closing blockers or declaring ready | [Checklist](references/checklist.md); [trace](references/trace.md); [questions](references/questions.md) |
| A wire protocol or a request for an IETF Internet-Draft | [Protocol and publication checks](references/protocol-spec.md) |
| A flow, diagram, graph or chart | [Diagrams](references/diagrams.md), then [drawing rules](references/diagram-drawing.md) |
| Evidence gathering, auditing an existing RFC, a disagreement source review cannot settle | [Workflow](references/workflow.md), with its optional `clasify` review |
| Locate an existing RFC or render accepted HTML | [Report commands](references/report-output.md#render-and-retrieve), [renderer](scripts/render-report.mjs) |

Save an authored project RFC and reply per the [saved report rules](output.md#saved-report): decision, expected effect, risks and document path. Keep `status: Proposed` until the owner accepts.
