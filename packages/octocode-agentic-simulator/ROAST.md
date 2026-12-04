# Simulator roast and repair record

The audit follows the [roast RFC](ROAST-RFC.md). Findings describe reproduced behavior in the working tree before repairs. Three independent lanes reviewed the engine, harness and workbench.

| Severity | Reproduction and consequence                                                                                                                                                                  | Repair and regression                                                                                                           |
| -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| High     | A mutating tool returned an unknown outcome. Crash and resume issued the same mutation a second time. The checkpoint rewound the warning but had no jurisdiction over the external effect.    | Keep mutation receipts across resume and stop on unresolved outcomes. Assert execution happens once and stale proof is cleared. |
| High     | A checkpoint and peer operation ran together. Resume restored a running task without any scheduled operation. The checkpoint preserved a ghost worker.                                        | Run checkpoints exclusively and test peers completing at the same or a later tick.                                              |
| High     | A worker crashed after a job's TTL. The simulation retroactively expired the running job and let a second job use the same worker concurrently. The serial worker had discovered time travel. | Preserve lane occupancy through the interrupted attempt and check terminal event ordering.                                      |
| High     | A required reply was blocked while an unrelated evidence check passed. CLI evaluation and its fault suite announced success. CI got a green light from the report that explained the failure. | Use the shared acceptance check for the evaluator and suite. Keep clean evidence-free diagnostics runnable.                     |
| Medium   | A user-shaped tool call got credit, a tool result without an ID disappeared, and broken usage counted differently per agent and across the fleet.                                             | Validate message role and IDs and classify usage once for both reports.                                                         |
| Low      | Real Chrome showed six audit checks and the browser test expected five. The test counted rows while overlooking which claims the report made.                                                 | Check the required audit entries by name.                                                                                       |

## Scope and limits

The package suite covers declared graph validation, scheduling, context, cache, memory, permissions, recovery, workflow presets, equal-work orchestration, and evidence and cost checks. The mailbox and topology campaigns exercise offline workload assumptions. Local runtime checks cover selected Octocode communication behavior. Provider billing, semantic compaction quality and the capacity of a live fleet require their own evidence. The mailbox and main context simulator remain separate models.

## Reproduction entry points

- [Engine regressions](tests/engine.test.mjs) exercise checkpoint exclusivity, unknown outcomes and committed mutation receipts.
- [Mailbox regressions](tests/mailbox.test.mjs) exercise queue occupancy, cancellation, expiry and lost receipts.
- [Trace regressions](tests/trace-import.test.mjs) exercise call identity, order and input, output and cached token accounting.
- [Workbench regressions](tests/workbench.test.mjs) and [browser checks](tests/browser.mjs) exercise assessment, CLI exit status and the visible verdict.
- Run `node tools/research.mjs` for the 42-run topology campaign and `node tools/mailbox.mjs` for the 12-run mailbox campaign.
