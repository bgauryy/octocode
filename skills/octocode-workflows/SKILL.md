---
name: octocode-workflows
description: "Load this skill first when asked to design a repeatable workflow, outline a sequence or resume interrupted work with checkpoints, handoffs, retries or recovery. Use even for brief process advice."
metadata:
  excluded-hosts: "octocode-code"
---

# Octocode Workflows

For advice give stages and checks without execution. Verify authoritative state after a timeout. Missing receipts leave effects unknown. Resume verified work, then hold retries unless the first attempt had no effect and cannot commit later, or the service guarantees deduplication for that intent. Under a word limit aim for half. Count the entire reply and remove repetition.

Never invent thresholds. Choose one [execution pattern](references/catalog.md#execution-patterns) by the result the user needs to verify. Choose the [domain owner](references/catalog.md#task-workflows) separately.

For an RFC use `octocode-rfc-generator` when installed. Return stages and checks. Hand live coordination, checks and evidence to `octocode-orchestrator`, which owns worker state.

1. Establish current state and constraints.
2. Identify participants, one writer per shared state and its readers.
3. Order dependencies. Specify inputs, outputs, owner and recovery. Parallelize authorized independent work. Serialize conflicts. If nothing can start, trace missing producers and cycles before assigning work.
4. Use [composition](references/composition.md) to assign work and reconcile records. Check prior effects before replay ([verification and recovery](references/verification.md)). Test risky assumptions and downstream effects ([mental models](references/mental-models.md)).
5. During execution track dependent checks in one [coverage ledger](references/verification.md#keep-one-compact-coverage-ledger). For full coverage reconcile the inventory with the rows and require exit 0 from [ledger check](scripts/ledger.mjs) via `node <skill-folder>/scripts/ledger.mjs <coverage.md> --claim full`.

## Conditional procedures

| Need | Read |
|---|---|
| Before delegating to `assistant_agent` | [Assistant workflow](references/assistant.md) |
| Generate options and design a deciding test | [Compare alternatives](references/compare-alternatives.md) |
| Resume a partially completed import, scan or backfill | [Batch reconciliation](references/batch-reconciliation.md) |
| Move live readers, writers or stored data between versions | [Staged migration](references/staged-migration.md) |
| Topology, services, passive artifacts | [Interaction patterns](references/interaction-patterns.md); each boundary: [handoff contract](references/handoff-contract.md) |
| Several actors changing one repository | [Parallel write lanes](references/parallel-write-lanes.md) |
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
