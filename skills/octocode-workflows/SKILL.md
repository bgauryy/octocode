---
name: octocode-workflows
description: "Design reusable workflows with roles, checkpoints and handoffs. Plan safe retries or resume interrupted work after partial changes."
metadata:
  labels: "reusable workflows, checkpoints, handoffs, safe retries, resume interrupted work"
  related-skills: "octocode-orchestrator octocode-reasoning octocode-consensus octocode-learning"
  excluded-hosts: "octocode-code"
---

# Octocode Workflows

For advice give only the stages and checks. Under a word limit prioritize the retry condition and omit optional steps. For live assignments use `octocode-orchestrator` if installed. Otherwise one coordinator tracks authorized work. For an RFC use `octocode-rfc-generator` if installed.

After a timeout verify authoritative state. Missing receipts leave effects unknown. Retry only if the first attempt had no effect and cannot commit later, or the service guarantees deduplication for that intent.

Choose one [execution pattern](references/catalog.md#execution-patterns) by the result to verify. Select the [domain owner](references/catalog.md#task-workflows) separately. Never invent thresholds.
For many unread candidates, [preview `clasify`](references/scout.md). One owner keeps the inventory and reply. Use the [offline helper](scripts/rank-sources.mjs) to [rank or resume](references/rank-sources.md) with checked references. Hand off pinned sources and gaps. Verify every required path.

1. Establish the goal, current state, constraints and acceptance check.
2. Identify participants, one writer per shared state and its readers.
3. Order dependencies. Specify inputs, outputs, owner and recovery. Parallelize authorized independent work. Serialize conflicts. If nothing can start, trace missing producers and cycles before assigning work.
4. Use [composition](references/composition.md) to assign work and reconcile records. Check prior effects before replay ([verification and recovery](references/verification.md)). Test risky assumptions and downstream effects ([mental models](references/mental-models.md)).
5. Track dependent execution checks in one [coverage ledger](references/verification.md#keep-one-compact-coverage-ledger). For full coverage reconcile the inventory with the rows and require exit 0 from [ledger check](scripts/ledger.mjs) via `node <skill-folder>/scripts/ledger.mjs <coverage.md> --claim full`. Without file or script access, keep rows inline and report only the checks actually verified.

## Conditional procedures

| Need | Read |
|---|---|
| Before delegating to `assistant_agent` | [Assistant workflow](references/assistant.md) |
| Generate options and design a deciding test | [Compare alternatives](references/compare-alternatives.md) |
| Resume a partially completed import, scan or backfill | [Batch reconciliation](references/batch-reconciliation.md) |
| Move live readers, writers or stored data between versions | [Staged migration](references/staged-migration.md) |
| Topology, services, passive artifacts | [Interaction patterns](references/interaction-patterns.md); each boundary: [handoff contract](references/handoff-contract.md) |
| Several actors changing one repository | [Parallel write lanes](references/parallel-write-lanes.md) |
| Organize a reasoning team or scale down to one agent | [Reasoning council](references/role-patterns.md#reasoning-council) |
| Duties or independent check | [Role patterns](references/role-patterns.md) |
| Whole-system scope without fan-out | [Single-actor BFS/DFS audit](references/single-actor-traversal.md) |
| Activate and replay a running change | [Runtime surgery](references/runtime-surgery.md) |
| Context, caches, memory, queues, repeated work | [Resource flow](references/resource-flow.md) |
| Shared machine builds, suites or servers | [Machine budget](references/machine-budget.md) and [snapshot](scripts/machine-snapshot.mjs) |
| Structural or semantic evidence | [AST and LSP workflows](references/ast-lsp-workflows.md) |
| Octocode tools by role or evidence question | [Role tools](references/role-tools.md) |
| Saved selection, handoff or completion | [Output](output.md); [renderer](scripts/render-report.mjs) for a requested report |

Give outcome, confidence, evidence, scope changes, independent checks, gaps and next action.

- Review — [evidence](references/evidence.md), [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
